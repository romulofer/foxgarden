//! Type parameters and lambdas, told by the project's own files.

use fg_core::Language;
use syntax::IncrementalParser;

use super::candidates_test::kotlin_tree_of;
use super::free_members_test::project_with_free_members;
use super::{Lists, known, labels, offered_after, offered_with};
use crate::free_members::FreeMembers;
use crate::widgets::editor::completion::insert_completion;
use crate::widgets::editor::widget::completion_sources;
use crate::widgets::editor::widget::type_lookup::KnownTypes;

/// `Reply<Order>` and `Service<Order, Line>` are read in files that do not know
/// the types they are given.
#[test]
fn a_dot_goes_through_the_projects_own_generic_types() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.List;\nclass Reply<T> {\n    T data;\n    List<T> all;\n    Reply<List<T>> asList() { return null; }\n}\n"),
        ("Service.java", "package api;\nabstract class Service<E extends Entity, L> extends Reader<E> {\n    protected E entity;\n    Reply<L> line() { return null; }\n    void run() {\n        entity.\n    }\n}\n"),
        ("Reader.java", "package api;\ninterface Reader<R> {\n    R read(int id);\n}\n"),
        ("Entity.java", "package shop;\nclass Entity {\n    int id;\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    int total;\n}\n"),
        ("Till.java", "package shop;\nclass Till {\n    static class Line { int old; }\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T, val next: Cell<T>?) {\n    val last = next!!.value\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::default();
    let offered = |language: Language, shop: &str, body: &str| {
        test_support::install_grammars();
        let source = shop.replace("BODY", &format!("{body}.x;"));
        let end = source.find(".x;").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
        let mut parser = IncrementalParser::new(language).unwrap();
        // The file is open, with more in it than on disk.
        let path = dir.path().join("Till.java");
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
        let items = completion_sources::dot_completion_candidates(language, parser.parse(&source), &source, end, &receiver, known);
        labels(&items.unwrap_or_default())
    };
    let till = "package shop;\nclass Till extends Service<Order, Till.Line> {\n    static class Line { int count; }\n    void run(Reply<Order> reply, Reply<Reply<Line>> deep, Cell<Order> cell) {\n        BODY\n    }\n}\n";
    let java = |body: &str| offered(Language::Java, till, body);
    assert_eq!(java("reply.data"), ["total"]);
    assert_eq!(java("reply.all.get(0)"), ["total"]);
    assert_eq!(java("reply.asList().data.get(0)"), ["total"]);
    assert_eq!(java("deep.data.data"), ["count"], "the edited text, not the file");
    assert_eq!(java("entity"), ["total"]);
    assert_eq!(java("line().data"), ["count"]);
    assert_eq!(java("read(1)"), ["total"], "through two supertypes");
    assert_eq!(java("cell.getNext().getValue()"), ["total"]);
    let service = "package api;\nabstract class Service<E extends Entity> {\n    protected E entity;\n    void run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Java, service, "entity"), ["id"], "what its bound has");

    let shop = "package shop\nclass Shop(val reply: Reply<Order>, val cell: Cell<Reply<Order>>) {\n    fun run() {\n        BODY\n    }\n}\n";
    let kotlin = |body: &str| offered(Language::Kotlin, shop, body);
    assert_eq!(kotlin("reply.data"), ["total"]);
    assert_eq!(kotlin("cell.next.value.asList()"), ["all", "asList", "data"]);
    assert_eq!(kotlin("cell.last.data"), ["total"], "told by its value");
}

/// `T` is an `Order` where the `Cell` is used, and its value is named so.
#[test]
fn the_parameters_of_a_lambda_are_named_by_what_the_type_holds() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Cell.kt", "package api\nclass Cell<T> {\n    fun each(by: (at: Int, T) -> Unit) { }\n    fun put(at: Int, by: () -> T) { }\n}\n"),
        ("Held.java", "package api;\nclass Held<T> {\n    void visit(java.util.function.BiConsumer<T, T> by) { }\n}\n"),
        ("Order.java", "package shop;\nclass Order { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let accepted = |body: &str| {
        let source = format!("package shop\nclass Shop(val cell: Cell<Order>, val held: Held<Order>) {{\n    fun run() {{\n        {body}.x\n    }}\n}}\n");
        let dot = source.find(".x").unwrap();
        let tree = kotlin_tree_of(&source);
        let items = completion_sources::dot_completion_candidates(Language::Kotlin, &tree, &source, dot, body, known(Some(&project), None));
        items.unwrap_or_default().iter().map(|item| insert_completion("", 0, 0, item).0).collect::<Vec<_>>()
    };
    assert_eq!(accepted("cell"), ["each { at, order ->  }", "put() { }"]);
    assert_eq!(accepted("held"), ["visit { order1, order2 ->  }"]);
}

/// `T` of the function is told by the type it is called on.
#[test]
fn a_function_that_extends_a_type_names_what_the_type_holds() {
    test_support::install_grammars();
    let (dir, project) = project_with_free_members();
    let source = "package shop\nclass Shop {\n    fun run(orders: List<Order>) {\n        orders.x\n    }\n}\n";
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let end = source.find(".x").unwrap();
    let items = completion_sources::dot_completion_candidates(Language::Kotlin, &kotlin_tree_of(source), source, end, "orders", known);
    let each = items.unwrap().into_iter().find(|item| item.label == "eachAt").unwrap();
    assert_eq!(each.lambda.unwrap().names, ["at", "order"]);
}

/// Files whose types stand for functions, none named after its type.
fn project_with_function_types() -> (tempfile::TempDir, fg_core::Project) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Rules.kt", "package shop\nfun interface Rule { fun check(order: Order, line: Line): Boolean }\ninterface Plain { fun check(order: Order) }\ntypealias Edit = Order.() -> Unit\ntypealias Visit<T> = (T, at: Int) -> Unit\ntypealias Lines = List<Line>\ntypealias Bill = Order\n"),
        ("Models.kt", "package shop\nclass Order(val total: Int, val lines: Lines)\nclass Line(val amount: Int)\n"),
        ("Sort.java", "package shop;\npublic interface Sort<T> {\n    int NONE = 0;\n    int compare(T first, T second);\n    default void turn() { }\n    static void none() { }\n}\n"),
        ("Two.java", "package shop;\npublic interface Two { void first(); void second(); }\n"),
        ("Till.kt", "package shop\nclass Till(val bill: Bill, val lines: Lines) {\n    fun ruled(by: Rule) { }\n    fun plain(by: Plain) { }\n    fun edit(by: Edit) { }\n    fun visit(from: Int, by: Visit<Line>) { }\n    fun sort(by: Sort<Line>) { }\n    fun two(by: Two) { }\n    fun sell(order: Order) { }\n    fun own(by: Own) { }\n}\nfun opened(by: Edit) { }\n"),
        ("Desk.java", "package shop;\npublic class Desk {\n    public void ruled(Rule by) { }\n    public void sell(Order order) { }\n    public void sort(Sort<Order> by) { }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

/// A `typealias`, a `fun interface` and Java's with one method, all declared in
/// other files.
#[test]
fn a_type_of_the_project_tells_which_function_is_given() {
    test_support::install_grammars();
    let (dir, project) = project_with_function_types();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
    let source = "package shop\ntypealias Own = (Order, Line) -> Unit\nclass Shop {\n    fun run(till: Till, desk: Desk) {\n        till.x\n        desk.x\n        op\n    }\n}\n";
    let tree = kotlin_tree_of(source);
    let given = |receiver: &str| {
        let end = source.find(&format!("{receiver}.x")).unwrap() + receiver.len();
        let items = completion_sources::dot_completion_candidates(Language::Kotlin, &tree, source, end, receiver, known).unwrap();
        let shown = items.into_iter().filter(|item| item.has_params).map(|item| match item.lambda {
            Some(lambda) => format!("{} {{{}}}", item.label, lambda.names.join(", ")),
            None => item.label,
        });
        shown.collect::<Vec<_>>()
    };
    assert_eq!(given("till"), ["ruled {order, line}", "plain", "edit {}", "visit {line, at}", "sort {first, second}", "two", "sell", "own {order, line}"]);
    assert_eq!(given("desk"), ["ruled {order, line}", "sell", "sort {first, second}"]);
    // A function of no type.
    let names = crate::widgets::editor::name_completion::Names { free_members: &free_members, library: None, path: &path };
    let fitting = names.fitting("op", &tree, source, Language::Kotlin, source.find(" op\n").unwrap() + 1);
    assert!(fitting.iter().any(|item| item.label == "opened" && item.lambda.is_some()));
}

/// What those types say of `this` and the parameters, and what a `typealias`
/// of another type has.
#[test]
fn a_dot_goes_through_the_types_an_alias_names() {
    let (dir, project) = project_with_function_types();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let shop = "package shop\nclass Shop(val stock: Int) {\n    fun run(till: Till, desk: Desk) {\n        BODY\n    }\n}\n";
    for (body, expected) in [
        ("till.bill@.", "total"),
        ("till.lines.first()@.", "amount"),
        ("till.bill.lines.first()@.", "amount"),
        ("till.ruled { order, line -> line@. }", "amount"),
        ("till.edit { this@. }", "total"),
        ("till.edit { lines.first()@. }", "amount"),
        ("till.visit(1) { line, at -> line@. }", "amount"),
        ("till.sort { a, b -> b@. }", "amount"),
        ("desk.sort { a, b -> b@. }", "total"),
        ("opened { this@. }", "total"),
        ("till.plain { this@. }", "stock"),
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, known).unwrap_or_default();
        assert!(offered.iter().any(|name| name == expected), "{body}: {offered:?}");
    }
}

/// `fun String.nest()` of a type is only there for a string where `this` is one
/// of that type.
#[test]
fn a_dot_offers_what_this_has_for_the_type() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("Router.kt"),
        "package web\nopen class Paths { fun String.root() = this\n    private fun String.kept() = 1 }\nclass Router : Paths() {\n    fun String.nest(by: Nested.() -> Unit): Order = Order()\n    fun Order.route(): Int = 1\n    fun <T> List<T>.all(): T = first()\n}\nclass Nested { fun String.leaf(by: Router.() -> Unit) = 1\n    val depth = 1 }\nclass Order { val total = 1 }\nfun router(by: Router.() -> Unit) { }\n",
    )
    .unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
    let shop = "package web\nclass Shop(val name: String, val orders: List<Order>) {\n    private fun String.mine() = Order()\n    fun run(order: Order) {\n        BODY\n    }\n}\n";
    let offered = |body: &str| offered_with(Language::Kotlin, shop, body, known).unwrap_or_default();

    assert_eq!(offered("name@."), ["mine"]);
    assert_eq!(offered("router { name@. }"), ["mine", "nest", "root"]);
    assert_eq!(offered("order@."), ["total"]);
    assert_eq!(offered("router { order@. }"), ["route", "total"]);
    // The chain goes through them, and `this` in what they are given is told.
    assert_eq!(offered("name.mine()@."), ["total"]);
    assert_eq!(offered("router { name.nest { }@. }"), ["route", "total"]);
    assert_eq!(offered("router { orders.all()@. }"), ["route", "total"]);
    assert_eq!(offered("router { name.nest { this@. } }"), ["depth"]);
    assert_eq!(offered("router { name.nest { name.leaf { this@. } } }"), [""; 0]);
    assert_eq!(offered("router { name.nest { name@. } }"), ["leaf", "mine", "nest", "root"]);
    assert_eq!(offered("name.nest { }@."), [""; 0]);
}

/// The type arguments of `Reply` are nowhere written: what it is given tells
/// them, which can be of a type of another file.
#[test]
fn a_dot_after_a_generic_call_goes_by_the_values_it_is_given() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.function.Function;\nclass Reply<T> {\n    T data;\n    Reply(T data) { }\n    static <T> Reply<T> ok(T data) { return null; }\n    static <T> Reply<T> empty() { return null; }\n    <R> Reply<R> turned(Function<T, R> by) { return null; }\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T, val note: String = \"\")\n"),
        ("Shelf.kt", "package shop\nclass Shelf(order: Order) {\n    val cell = Cell(order.customer)\n    fun made() = Reply(cell)\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    Customer customer;\n    Customer owner() { return null; }\n}\n"),
        ("Customer.java", "package shop;\nclass Customer {\n    int age;\n}\n"),
        ("Plain.java", "package shop;\nclass Plain {\n    int count;\n    Plain(Order order) { }\n}\n"),
        ("Named.java", "package api;\ninterface Named<T> {\n    static <E> Reply<E> of(Named<E> named) { return null; }\n}\n"),
        ("Sorted.java", "package api;\nabstract class Sorted<K, V> implements Named<V> {\n}\n"),
        ("Box.java", "package shop;\nclass Box<T> extends Sorted<String, T> {\n    Box(T data) { }\n}\n"),
        ("Tin.kt", "package shop\nclass Tin<T>(val it: T) : Named<T>\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, shop: &str, body: &str| {
        let source = shop.replace("BODY", &format!("{body}.x;"));
        let end = source.find(".x;").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap().to_string();
        let mut parser = IncrementalParser::new(language).unwrap();
        let items = completion_sources::dot_completion_candidates(language, parser.parse(&source), &source, end, &receiver, known(Some(&project), None));
        labels(&items.unwrap_or_default())
    };

    let till = "package shop;\nclass Till {\n    void run(Order order) {\n        BODY\n    }\n}\n";
    let java = |body: &str| offered(Language::Java, till, body);
    for body in [
        "new Reply<>(order).data.customer",
        "new Reply<>(order.customer).data",
        "var reply = new Reply<>(order.owner());\n        reply.data",
        "Reply.ok(order).data.owner()",
        "Reply.ok(Reply.ok(order).data).data.customer",
        "Reply.<Customer>empty().data",
        "Reply.ok(order).turned(o -> order.customer).data",
        "new Cell<>(order.customer).getValue()",
        "Named.of(new Box<>(order.customer)).data",
    ] {
        assert_eq!(java(body), ["age"], "{body}");
    }
    assert_eq!(java("new Plain(order)"), ["count"]);
    assert_eq!(java("new Reply<>(nothing)"), ["data", "turned"], "its members all the same");
    assert_eq!(java("Reply.ok(nothing).data"), [""; 0]);

    let shop = "package shop\nclass Shop(val order: Order) {\n    fun run() {\n        BODY\n    }\n}\n";
    let kotlin = |body: &str| offered(Language::Kotlin, shop, body);
    for body in [
        "Reply(order).data.customer",
        "Cell(order.customer).value",
        "Cell(note = \"a\", value = order.customer).value",
        "val cell = Cell(order.customer)\n        cell.value",
        "Shelf(order).cell.value",
        "Shelf(order).made().data.value",
        "Reply.ok(order).data.customer",
        "Reply.empty<Customer>().data",
        "Named.of(Box(order.customer)).data",
        "Named.of(Tin(order.customer)).data",
    ] {
        assert_eq!(kotlin(body), ["age"], "{body}");
    }
    assert_eq!(kotlin("Plain(order)"), ["count"]);

    // `this` of a generic type, and a lambda's before the class around it.
    let own = "package shop;\nclass Own<T> {\n    Customer kept;\n    void run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Java, own, "new Reply<>(this).data.kept"), ["age"]);
    let own = "package shop\nclass Own<T> {\n    val kept: Customer = make()\n    fun run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Kotlin, own, "Reply(this).data.kept"), ["age"]);
    let own = "package shop\nclass Own(val customer: Plain) {\n    fun on(by: Order.() -> Unit) { }\n    fun run() {\n        BODY\n    }\n}\n";
    assert_eq!(offered(Language::Kotlin, own, "on { customer"), ["age"]);
}

/// What a method gives to the lambda it is called with is told by its
/// declaration, each type on the way in a file of its own.
#[test]
fn a_lambdas_parameter_is_what_the_projects_function_gives_it() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Reply.java", "package api;\nimport java.util.function.*;\nclass Reply<T> extends Base<T> {\n    T data;\n    static <T> Reply<T> ok(T data) { return null; }\n    <R> Reply<R> turned(Function<T, R> by) { return null; }\n    void ruled(Rule<T> rule) { }\n}\n"),
        ("Base.java", "package api;\nclass Base<B> {\n    void inherited(java.util.function.Consumer<B> by) { }\n}\n"),
        ("Rule.java", "package api;\ninterface Rule<V> {\n    boolean test(V value);\n}\n"),
        ("Order.java", "package shop;\nclass Order {\n    Customer customer;\n}\n"),
        ("Customer.java", "package shop;\nclass Customer {\n    int age;\n}\n"),
        ("Cell.kt", "package api\nclass Cell<T>(val value: T) {\n    fun each(by: (T) -> Unit) { }\n}\n"),
        ("Held.java", "package api;\nclass Held<T> {\n    Held(T first, java.util.function.Consumer<T> by) { }\n    static class Part { Part(java.util.function.Consumer<Customer> by) { } }\n}\n"),
        ("Page.kt", "package api\nclass Page<T>(val title: String = \"\", by: Page<T>.(T) -> Unit)\nfun interface Check { fun check(customer: Customer): Boolean }\n"),
        ("Tools.kt", "package shop\nfun <T> held(data: T): Cell<T> = Cell(data)\nfun Order.owner(by: (Customer) -> Unit) { }\nfun <T> T.logged(): T = this\nfun opened(by: (Order) -> Unit) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();

    let till = "package shop;\nclass Till {\n    void run(Order order, Reply<Customer> reply) {\n        BODY\n    }\n    void own(java.util.function.Consumer<Customer> by) { }\n}\n";
    for body in [
        "reply.turned(c -> c@.);",
        "reply.ruled(c -> c@.);",
        "reply.inherited(c -> { c@. });",
        "Reply.ok(order).turned(o -> o.customer).turned(c -> c@.);",
        "Reply.ok(order).turned(o -> o.customer).data@.",
        "own(c -> c@.);",
        "new Cell<>(order.customer).each(c -> c@.);",
        // Given to what creates a value.
        "new Held<>(order.customer, c -> c@.);",
        "new Held<Customer>(null, c -> { c@. });",
        "new Held.Part(c -> c@.);",
    ] {
        assert_eq!(offered_after(Language::Java, till, body, &project), Some(vec!["age".to_string()]), "{body}");
    }
    for source in [
        "class Mine extends Held<Customer> {\n    Mine() {\n        BODY\n    }\n}\n",
        "class Outer {\n    static class Mine extends Held<Customer> {\n        Mine() {\n            BODY\n        }\n    }\n}\n",
    ] {
        for body in ["super(null, c -> c@.);", "super(null, c -> c@.)", "super(null, c -> { c@. });"] {
            assert_eq!(offered_after(Language::Java, source, body, &project), Some(vec!["age".to_string()]), "{body} {source}");
        }
    }
    let sum = "enum Sum {\n    BODY\n    Sum(int at, java.util.function.Consumer<Customer> by) { }\n    Sum() { AFTER }\n}\n";
    for body in ["ADD(1, c -> c@.);", "ADD(1, c -> { c@. }), LESS(2, c -> { });"] {
        assert_eq!(offered_after(Language::Java, &sum.replace("AFTER", ""), body, &project), Some(vec!["age".to_string()]), "{body}");
    }
    let this = sum.replace("BODY", "ADD;").replace("AFTER", "BODY");
    assert_eq!(offered_after(Language::Java, &this, "this(1, c -> c@.);", &project), Some(vec!["age".to_string()]));

    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let shop = "package shop\nclass Shop(val order: Order, val cell: Cell<Customer>) {\n    fun run() {\n        BODY\n    }\n}\n";
    for body in [
        "cell.each { it@. }",
        "cell.each { c -> c@. }",
        "Cell(order.customer).each { it@. }",
        "held(order.customer).value@.",
        "held(order).value.customer@.",
        "held(order.customer).each { it@. }",
        "order.owner { it@. }",
        "order.customer.logged()@.",
        "opened { it.customer@. }",
        "Held(order.customer) { it@. }",
        "Page<Customer> { it@. }",
        "Page<Customer>(\"a\") { c -> c@. }",
        "Rule<Customer> { it@. }",
        "Held.Part { it@. }",
        "api.Page<Customer> { it@. }",
        "api.Page<Customer>(\"a\") { c -> c@. }",
        "val page = object : Page<Customer>(\"a\", { it@. }) { }",
        "val all: List<Customer> = order.all\n        all.sortedWith(compareBy { it@. })",
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) }).unwrap_or_default();
        assert_eq!(offered.first().map(String::as_str), Some("age"), "{body}: {offered:?}");
    }
    for (source, body) in [
        ("BODY\n", "class Mine : Page<Customer>(\"a\", { it@. })"),
        ("BODY\n", "class Mine(val at: Int) : Page<Customer>(\"a\", { c -> c@. }) { }"),
        ("class Mine : Page<Customer> {\n    BODY\n}\n", "constructor() : super(\"a\", { it@. })"),
        ("class Mine(at: Int, by: (Customer) -> Unit) {\n    BODY\n}\n", "constructor() : this(1, { it@. })"),
        ("enum class Mine(at: Int, by: (Customer) -> Unit) {\n    BODY\n}\n", "ADD(1, { it@. }), LESS(2, { })"),
    ] {
        let offered = offered_with(Language::Kotlin, source, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) }).unwrap_or_default();
        assert_eq!(offered.first().map(String::as_str), Some("age"), "{body}: {offered:?}");
    }
}

/// A builder and what it builds, each in a file of its own.
#[test]
fn this_in_a_lambda_is_what_the_projects_function_makes_it() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Page.kt", "package page\nclass Page : Block() {\n    val title = Title()\n    fun head(by: Head.() -> Unit) { }\n    fun <T> table(rows: List<T>, by: Table<T>.() -> Unit) { }\n}\n"),
        ("Block.kt", "package page\nopen class Block {\n    fun block(by: Block.() -> Unit) { }\n    val depth = Depth()\n}\n"),
        ("Head.kt", "package page\nclass Head {\n    val meta = Title()\n}\n"),
        ("Table.kt", "package page\nclass Table<T> {\n    fun row(by: T.(Int) -> Unit) { }\n}\n"),
        ("Title.kt", "package page\nclass Title {\n    val text = 1\n}\n"),
        ("Depth.kt", "package page\nclass Depth {\n    val level = 1\n}\n"),
        ("Dsl.kt", "package page\nfun page(by: Page.() -> Unit) { }\nfun <T> T.change(by: T.() -> Unit): T = this\nfun title() = Depth()\nfun Page.foot(by: Title.() -> Unit) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let is_offered = |offered: &Option<Vec<String>>, expected: Option<&str>| match (offered, expected) {
        (Some(names), Some(expected)) => names.iter().any(|name| name == expected),
        (offered, expected) => offered.is_none() && expected.is_none(),
    };
    let shop = "package page\nclass Shop(val titles: List<Title>, val own: Own) {\n    class Own(val stock: Int)\n    fun title() = Title()\n    fun run() {\n        BODY\n    }\n}\nfun Head.alone() {\n    AFTER\n}\n";
    for (body, expected) in [
        ("page { this@. }", Some("title")),
        ("page { title@. }", Some("text")),
        ("page { depth@. }", Some("level")),
        ("page { head { this@. } }", Some("meta")),
        ("page { head { meta@. } }", Some("text")),
        ("page { head { title@. } }", Some("text")),
        ("page { block { block { depth@. } } }", Some("level")),
        ("page { foot { this@. } }", Some("text")),
        ("page { own@. }", Some("stock")),
        // A member of the type around comes before a function of no type.
        ("page { title()@. }", Some("text")),
        ("page { table(titles) { row { this@. } } }", Some("text")),
        ("page { table(titles) { row { at -> text; this@. } } }", Some("text")),
        ("Head().change { meta@. }", Some("text")),
        ("page { titles.forEach { depth@. } }", Some("level")),
        ("page { nothing@. }", None),
    ] {
        let offered = offered_with(Language::Kotlin, shop, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) });
        assert!(is_offered(&offered, expected), "{body}: {offered:?}");
    }
    let alone = shop.replace("BODY", "").replace("AFTER", "BODY");
    for (body, expected) in [("meta@.", "text"), ("page { meta@. }", "text"), ("page { this@. }", "title"), ("title()@.", "level")] {
        let offered = offered_with(Language::Kotlin, &alone, body, KnownTypes { free_members: &free_members, ..known(Some(&project), None) });
        assert!(is_offered(&offered, Some(expected)), "{body}: {offered:?}");
    }
}

/// Each type on the way is in a file of its own.
#[test]
fn a_dot_after_a_java_lambda_offers_what_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "import java.util.List;\nclass Order {\n    Customer customer;\n    List<Line> lines;\n    Customer getCustomer() { return customer; }\n    static class Line { int amount; }\n}\n"),
        ("Customer.java", "class Customer {\n    String name;\n    Order last;\n}\n"),
        ("Mapper.java", "class Mapper {\n    Dto toDto(Order order) { return null; }\n}\n"),
        ("Dto.java", "record Dto(int total) { }\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let shop = "import java.util.List;\nclass Shop {\n    List<Order> orders;\n    Mapper mapper;\n    void run() {\n        BODY\n    }\n}\n";
    // The first by name.
    let offered = |body: &str| offered_after(Language::Java, shop, body, &project).map(|names| names[0].clone());

    for (body, expected) in [
        ("orders.stream().map(o -> o.customer).findFirst().get()@.", Some("last")),
        ("orders.stream().map(Order::getCustomer).filter(c -> c@.)", Some("last")),
        ("orders.stream().map(o -> o.customer).map(c -> c.last).toList().get(0)@.", Some("customer")),
        ("orders.stream().flatMap(o -> o.lines.stream()).filter(l -> l@.)", Some("amount")),
        ("orders.stream().map(mapper::toDto).toList().get(0)@.", Some("total")),
        ("orders.stream().map(Dto::new).toList().get(0)@.", Some("total")),
        ("var byCustomer = orders.stream().collect(Collectors.groupingBy(Order::getCustomer)); byCustomer.forEach((c, all) -> c@.);", Some("last")),
        ("orders.stream().collect(Collectors.groupingBy(o -> o@.))", Some("customer")),
        ("orders.stream().map(o -> 1).findFirst().get()@.", None),
    ] {
        assert_eq!(offered(body).as_deref(), expected, "{body}");
    }
}

#[test]
fn a_dot_after_a_kotlin_lambda_offers_what_it_returns() {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        // `Line` has no file of its own.
        ("Order.kt", "class Order(val customer: Customer, val lines: List<Line>) {\n    val names = lines.map { it.product }\n}\n\nclass Line(val product: Product)\n"),
        ("Customer.kt", "class Customer(val name: String, val last: Order)\n"),
        ("Product.kt", "class Product(val price: Int)\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    // Nor has `Dto`, which the edited file declares.
    let shop = "class Shop(val orders: List<Order>) {\n    fun run() {\n        BODY\n    }\n}\n\nclass Dto(val total: Int)\n";
    // The first by name.
    let offered = |body: &str| offered_after(Language::Kotlin, shop, body, &project).map(|names| names[0].clone());

    for (body, expected) in [
        ("orders.map { it.customer }.first()@.", Some("last")),
        ("orders.map(Order::customer).forEach { it@. }", Some("last")),
        ("orders.flatMap { it.lines }.forEach { it@. }", Some("product")),
        ("orders.first().lines.map { it.product }.forEach { it@. }", Some("price")),
        ("orders.first().names.first()@.", Some("price")),
        ("orders.map { Dto(1) }.first()@.", Some("total")),
        ("orders.first().customer.last.lines.map { Dto(1) }.first()@.", Some("total")),
        ("orders.groupBy { it.customer }.forEach { (customer, all) -> customer@. }", Some("last")),
        ("orders.first().let { it.customer }@.", Some("last")),
        ("orders.first().customer.apply { this@. }", Some("last")),
        ("orders.first().apply { customer@. }", Some("last")),
        ("with(orders.first().customer) { last@. }", Some("customer")),
        ("orders.map { it.customer }.map { it.last }.map { it.customer }.map { it.last }.map { it.customer }.first()@.", Some("last")),
        ("orders.map { it.nothing }.first()@.", None),
    ] {
        assert_eq!(offered(body).as_deref(), expected, "{body}");
    }
}
