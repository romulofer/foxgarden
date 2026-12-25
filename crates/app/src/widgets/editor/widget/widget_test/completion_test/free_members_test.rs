//! What the project's files declare outside of any type.

use std::path::Path;

use fg_core::Language;
use syntax::IncrementalParser;

use super::Lists;
use crate::free_members::FreeMembers;
use crate::widgets::editor::widget::completion_sources;
use crate::widgets::editor::widget::type_lookup::KnownTypes;

/// The project the tests of functions declared outside of any type read.
pub(super) fn project_with_free_members() -> (tempfile::TempDir, fg_core::Project) {
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.kt", "package shop\n\nopen class Order(val id: Long) : Entity() {\n    fun close() = Unit\n}\n"),
        ("Entity.kt", "package shop\n\nopen class Entity {\n    val version = 1\n}\n"),
        ("OrderDto.kt", "package shop.api\n\nclass OrderDto(val total: Int)\n"),
        (
            "Mappers.kt",
            "package shop.api\n\nimport shop.Order\n\nfun Order.toDto() = OrderDto(1)\nfun Order.close() = 1\nprivate fun Order.hidden() = 1\nfun List<Order>.toDtos(): List<OrderDto> = map { it.toDto() }\nfun Collection<Order>.oldest(): Order = first()\nfun <T> List<T>.eachAt(by: (at: Int, T) -> Unit) { }\nfun createOrder(id: Long): Order = Order(id)\nval defaultOrder = createOrder(1)\n",
        ),
        ("Entities.kt", "package shop\n\nfun Entity.reload(): Entity = this\nfun Any.describe(): String = toString()\n"),
        ("Shop.kt", "package shop\n\nfun Order.onlyOnDisk() = 1\n"),
        ("Legacy.java", "package shop;\n\npublic class Legacy {\n    public Order getOrder() { return null; }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

/// What `.` after `body` in `Shop.kt` offers, each name with what it imports.
fn offered_with_imports(header: &str, body: &str) -> Vec<String> {
    test_support::install_grammars();
    let (dir, project) = project_with_free_members();
    let source = format!("package shop\n\n{header}\nclass Shop {{\n    fun run(order: Order, orders: List<Order>, legacy: Legacy) {{\n        {body}.x\n    }}\n}}\n");
    let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
    let tree = parser.parse(&source).clone();
    let end = source.find(".x\n").unwrap();
    let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
    let free_members = FreeMembers::of_project(Language::Kotlin, &project);
    let path = dir.path().join("Shop.kt");
    let known = KnownTypes { project: Some(&project), library: Some(&Lists), free_members: &free_members, path: &path };
    let items = completion_sources::dot_completion_candidates(Language::Kotlin, &tree, &source, end, receiver, known).unwrap_or_default();
    items.into_iter().map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect()
}

#[test]
fn a_dot_offers_the_projects_functions_that_extend_the_type() {
    let to_dto = "toDto (shop.api.toDto)";
    let of_order = ["id", "close", "version", "reload", "describe", to_dto];
    let sorted = |names: &[&str]| {
        let mut names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        names.sort_unstable();
        names
    };
    let offered = |header: &str, body: &str| {
        let mut names = offered_with_imports(header, body);
        names.sort_unstable();
        names
    };
    // Not the `private` one, nor one the edited file no longer has.
    assert_eq!(offered("", "order"), sorted(&of_order));
    // Imported already, by itself or with its package.
    let imported = ["id", "close", "version", "reload", "describe", "toDto"];
    assert_eq!(offered("import shop.api.toDto", "order"), sorted(&imported));
    assert_eq!(offered("import shop.api.*", "order"), sorted(&imported));
    // By the name the import gives it.
    let renamed = ["id", "close", "version", "reload", "describe", "asDto"];
    assert_eq!(offered("import shop.api.toDto as asDto", "order"), sorted(&renamed));
    // Those the file declares itself, `private` too.
    let with_own = [&of_order[..], &["mine"]].concat();
    assert_eq!(offered("private fun Order.mine() = 1", "order"), sorted(&with_own));
    assert_eq!(offered("", "orders"), sorted(&["describe", "eachAt (shop.api.eachAt)", "oldest (shop.api.oldest)", "toDtos (shop.api.toDtos)"]));
    // `Order` has nothing without a value but its own.
    assert_eq!(offered("", "Order"), Vec::<String>::new());
}

#[test]
fn a_chain_goes_through_functions_declared_outside_of_any_type() {
    let has = |header: &str, body: &str, name: &str| {
        let names = offered_with_imports(header, body);
        assert!(names.iter().any(|offered| offered == name), "{header} {body}: {names:?}");
    };
    has("import shop.api.toDto", "order.toDto()", "total");
    // Also before its import is there.
    has("", "order.toDto()", "total");
    has("import shop.api.toDto as asDto", "order.asDto()", "total");
    has("import shop.api.toDto as asDto", "orders.oldest().asDto()", "total");
    has("import shop.api.OrderDto as Dto", "Dto(1)", "total");
    has("import shop.api.OrderDto as Dto\nval last: Dto? = null", "last", "total");
    has("import shop.api.createOrder as made", "made(1)", "id");
    has("", "order.reload()", "version");
    has("", "orders.toDtos().first()", "total");
    has("", "orders.oldest()", "id");
    has("", "orders.map { it.toDto() }.first()", "total");
    has("", "orders.map(Order::toDto).first()", "total");
    has("", "createOrder(1)", "id");
    has("", "createOrder(1).toDto()", "total");
    has("", "defaultOrder", "id");
    has("", "legacy.order.toDto()", "total");
    has("fun make() = Order(1)", "make()", "id");
    has("fun Order.copied() = createOrder(id)", "order.copied()", "id");
    // A value is not what a function without one is called on.
    assert_eq!(offered_with_imports("", "order.createOrder(1)"), Vec::<String>::new());
}

/// A project with functions outside of any type, or in an `object`, and what a
/// file in either language is offered of them.
#[test]
fn a_dot_finds_what_kotlin_declares_outside_of_a_class() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "package shop;\npublic class Order extends Entity {\n    public Line getLine() { return null; }\n}\n"),
        ("Entity.java", "package shop;\npublic class Entity {\n    public long id;\n}\n"),
        ("Line.java", "package shop;\npublic class Line {\n    public int amount;\n}\n"),
        (
            "Mappers.kt",
            "package shop\n\nfun Order.toLine(): Line = line\nfun <T> firstOf(all: List<T>): T = all[0]\nval lastLine: Line = TODO()\nfun List<Entity>.saved(): Line = TODO()\nfun MutableList<Entity>.filled(): Line = TODO()\n",
        ),
        ("Mapping.kt", "package shop\n\nobject Mapping {\n    fun Order.toText(): Line = line\n    fun make() = 1\n}\n"),
        ("Named.kt", "@file:JvmName(\"Lines\")\npackage shop\n\nfun find(): Line = TODO()\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, body: &str| -> Vec<String> {
        let (file, source) = match language {
            Language::Java => ("Shop.java", "package shop;\nimport java.util.List;\nclass Shop {\n    void run(Order order, List<Order> orders) { BODY.x; }\n}\n"),
            _ => ("Shop.kt", "package shop\nclass Shop {\n    fun run(order: Order, orders: List<Order>, all: MutableList<Order>) { BODY.x }\n}\n"),
        };
        let source = source.replace("BODY", body);
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let free_members = FreeMembers::of_project(language, &project);
        let path = dir.path().join(file);
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: &path };
        let items = completion_sources::dot_completion_candidates(language, &tree, &source, end, receiver, known).unwrap_or_default();
        items.into_iter().map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect()
    };

    for (body, expected) in [
        ("MappersKt", &["toLine", "firstOf", "getLastLine", "saved", "filled"][..]),
        ("MappersKt.toLine(order)", &["amount"]),
        ("MappersKt.getLastLine()", &["amount"]),
        ("MappersKt.firstOf(orders)", &["getLine", "id"]),
        ("Lines.find()", &["amount"]),
        ("NamedKt", &[]),
    ] {
        assert_eq!(offered(Language::Java, body), expected, "{body}");
    }
    let has = |body: &str, name: &str| offered(Language::Kotlin, body).iter().any(|offered| offered == name);
    assert!(has("order", "toLine") && has("order", "toText (shop.Mapping.toText)"));
    assert!(has("order.toText()", "amount") && !has("order", "make"));
    // A list of orders is one of entities, but not one that takes them.
    assert!(has("orders", "saved") && has("orders.saved()", "amount"));
    assert!(!has("orders", "filled") && !has("all", "filled"));
    assert_eq!(offered(Language::Kotlin, "MappersKt"), Vec::<String>::new());
}

/// Run with `--release --ignored --nocapture`: how long the project's files
/// take to read, on a thread, and what a typed `.` then costs.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_large_projects_free_members() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    let body: String = (0..60).map(|at| format!("    fun member{at}(order: Type{at}): Int = order.id + {at}\n")).collect();
    for file in 0..3000 {
        let functions = format!("\nfun Type{file}.toDto(): Type1 = Type1()\nfun List<Type{file}>.total() = 1\nfun Any.of{file}() = 1\n");
        let functions = if file % 10 == 0 { functions.as_str() } else { "" };
        let source = format!("package shop.p{file}\n\nclass Type{file} {{\n{body}}}\n{functions}");
        std::fs::write(dir.path().join(format!("Type{file}.kt")), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let mut state = crate::free_members::FreeMembersState::default();
    for round in ["first", "again"] {
        state.tree_changed();
        let start = std::time::Instant::now();
        state.refresh(Language::Kotlin, &project, false);
        let on_the_ui_thread = start.elapsed();
        state.read_now(Language::Kotlin, &project);
        println!("read {round}: {on_the_ui_thread:?} on the UI thread, {:?} in all", start.elapsed());
    }
    let free_members = state.found();
    for body in ["order", "order.toDto()", "order.toDto().toDto().toDto()"] {
        let source = format!("package shop\n\nclass Shop {{\n    fun run(order: Type10) {{\n        {body}.x\n    }}\n}}\n");
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x\n").unwrap();
        let known = KnownTypes { project: Some(&project), library: None, free_members: &free_members, path: Path::new("") };
        let mut times: Vec<_> = (0..51)
            .map(|_| {
                let start = std::time::Instant::now();
                let items = completion_sources::dot_completion_candidates(Language::Kotlin, &tree, &source, end, "", known);
                (start.elapsed(), items.map_or(0, |items| items.len()))
            })
            .collect();
        times.sort_unstable();
        println!("{body}. : {:?}", times[25]);
    }
}
