use fg_core::Project;
use fg_extension::{MemberStep, MemberView, TypeMember};
use syntax::IncrementalParser;

use super::*;

/// Has `Orders` and `orderOf` of `org.lib`, and `java.util.List`.
struct Library;

impl TypeLibrary for Library {
    fn has_type(&self, _type_name: &str) -> bool {
        false
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, _step: &MemberStep) -> Option<(String, MemberView)> {
        None
    }

    fn names(&self, language_id: &str, prefix: &str, limit: usize) -> Vec<FreeMember> {
        let all = [("org.lib", "Order", MemberKind::Type), ("org.lib", "orderOf", MemberKind::Method), ("java.util", "List", MemberKind::Type)];
        let found = all.into_iter().filter(|(_, name, kind)| fit(name, prefix).is_some() && (*kind == MemberKind::Type || language_id == "kotlin")).map(|(package, name, kind)| FreeMember {
            member: TypeMember { name: name.to_string(), kind, type_text: String::new(), params: Vec::new(), read_only: true, is_common: false, lambda: None },
            extends: Vec::new(),
            receiver: String::new(),
            type_parameters: Vec::new(),
            qualified_name: format!("{package}.{name}"),
            visibility: Visibility::Everywhere,
            holder: None,
        });
        found.take(limit).collect()
    }
}

/// A project with `edited`, a file's name and what it has on disk.
fn project(edited: (&str, &str)) -> (tempfile::TempDir, Project) {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("Order.java", "package shop.data;\npublic class Order {}\nclass OrderHelper {}\n"),
        ("OrderDto.kt", "package shop.api\n\nclass OrderDto(val id: Long)\nprivate class OrderSecret\n"),
        ("Mappers.kt", "package shop.api\n\nfun Order.toDto() = 1\nfun orderWith(id: Long): Order = Order()\nfun orderWith() = 1\nprivate fun orderHidden() = 1\nval orderLimit = 10\n"),
        ("Makers.java", "package shop.data;\npublic class Makers {\n    public static Order makeOrder(long id) { return null; }\n    static Order makeHidden() { return null; }\n}\n"),
    ];
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text).unwrap();
    }
    std::fs::write(dir.path().join(edited.0), edited.1).unwrap();
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    (dir, project)
}

/// The names offered for the last word of `body`, in a method of a file that
/// starts with `header`, each with where it comes from.
fn offered(language: Language, header: &str, body: &str) -> Vec<String> {
    with_the_last_word(language, header, body, |names, word, tree, text, start| {
        let items = names.fitting(word, tree, text, language, start);
        items.into_iter().map(|item| format!("{} {}", item.label, item.import.unwrap())).collect()
    })
}

/// The same for what may be imported to have it.
fn importable(language: Language, header: &str, body: &str) -> Vec<String> {
    with_the_last_word(language, header, body, |names, word, tree, text, start| names.imports_of(word, tree, text, language, start))
}

fn with_the_last_word<T>(language: Language, header: &str, body: &str, ask: impl FnOnce(Names, &str, &Tree, &str, usize) -> T) -> T {
    let (path, on_disk, method) = match language {
        Language::Java => ("Edited.java", "package shop;\npublic class OrderStale {}\n", "void run()"),
        _ => ("Edited.kt", "package shop\nclass OrderStale\nfun orderStale() = 1\n", "fun run()"),
    };
    let (dir, project) = project((path, on_disk));
    let mut state = crate::free_members::FreeMembersState::default();
    state.observe(Some(dir.path()));
    state.read_now(language, &project);
    let text = format!("{header}\n\nclass Edited {{\n    {method} {{\n        {body}\n    }}\n}}\n");
    let end = text.rfind(body).unwrap() + body.len();
    let start = text[..end].trim_end_matches(char::is_alphanumeric).len();
    let mut parser = IncrementalParser::new(language).unwrap();
    let tree = parser.parse(&text);
    let names = Names { free_members: &state.found(), library: Some(&Library), path: &dir.path().join(path) };
    ask(names, &text[start..end], tree, &text, start)
}

#[test]
fn a_name_in_use_is_imported_from_wherever_it_is_declared() {
    let java = |header, body| importable(Language::Java, header, body);
    assert_eq!(java("package shop;", "new Order"), ["shop.data.Order", "org.lib.Order"]);
    assert_eq!(java("package shop;", "OrderDto"), ["shop.api.OrderDto"]);
    for body in ["Ord", "OrDt", "Order order", "order.Order", "// Order"] {
        assert_eq!(java("package shop;", body), Vec::<String>::new(), "{body}");
    }
    for header in ["package shop;\n\nimport org.lib.Order;", "package shop;\n\nimport org.other.Order;", "package shop.data;"] {
        assert_eq!(java(header, "new Order"), Vec::<String>::new(), "{header}");
    }
    assert_eq!(importable(Language::Kotlin, "package shop", "orderWith"), ["shop.api.orderWith"]);
}

#[test]
fn a_java_file_is_offered_the_types_of_both_languages_and_of_the_libraries() {
    let all = ["Order shop.data.Order", "OrderDto shop.api.OrderDto", "Order org.lib.Order"];
    assert_eq!(offered(Language::Java, "package shop;", "Ord"), all);
    assert_eq!(offered(Language::Java, "package shop;", "new OrD"), all, "the other letters in either case");
    assert_eq!(offered(Language::Java, "package shop;", "OrDt"), all[1..2], "by the starts of its words");
    assert_eq!(offered(Language::Java, "package shop;", "Or"), all[..2], "too short for the libraries");
    assert_eq!(offered(Language::Java, "package shop;", "O"), Vec::<String>::new());
    assert_eq!(offered(Language::Java, "package shop;", "ord"), Vec::<String>::new());
    assert_eq!(offered(Language::Java, "package shop;", "Order ord"), Vec::<String>::new());
    // Those of its own package only are seen from there.
    let from_data = ["Order shop.data.Order", "OrderDto shop.api.OrderDto", "OrderHelper shop.data.OrderHelper"];
    assert_eq!(offered(Language::Java, "package shop.data;", "Ord"), from_data);
}

#[test]
fn a_java_file_alone_is_offered_the_class_for_a_kotlin_files_functions() {
    assert_eq!(offered(Language::Java, "package shop;", "Mapp"), ["MappersKt shop.api.MappersKt"]);
    assert_eq!(importable(Language::Java, "package shop;", "MappersKt"), ["shop.api.MappersKt"]);
    assert_eq!(offered(Language::Kotlin, "package shop", "Mapp"), Vec::<String>::new());
}

#[test]
fn a_static_method_is_offered_with_the_type_it_is_called_on() {
    let written = |language, header: &str, body: &str| {
        with_the_last_word(language, header, body, |names, word, tree, text, start| {
            let items = names.fitting(word, tree, text, language, start).into_iter();
            items.map(|item| format!("{} {} {}", item.written.unwrap_or(item.label), item.import.unwrap(), item.detail.unwrap_or_default())).collect::<Vec<_>>()
        })
    };
    let after_its_type = ["Makers.makeOrder shop.data.Makers Makers · Order"];
    for (language, header) in [(Language::Java, "package shop;"), (Language::Kotlin, "package shop")] {
        assert_eq!(written(language, header, "mak"), after_its_type);
        assert_eq!(written(language, header, "ma"), [""; 0]);
    }
    assert_eq!(written(Language::Java, "package shop;", "new mak"), [""; 0]);
    let of_its_package = ["Makers.makeOrder shop.data.Makers Makers · Order", "Makers.makeHidden shop.data.Makers Makers · Order"];
    assert_eq!(written(Language::Java, "package shop.data;", "mak"), of_its_package);
    // The file has it, or another type of that name.
    let imported = ["makeOrder shop.data.Makers.makeOrder Order"];
    assert_eq!(written(Language::Java, "package shop;\n\nimport static shop.data.Makers.makeOrder;", "mak"), imported);
    assert_eq!(written(Language::Java, "package shop;\n\nimport org.other.Makers;", "mak"), [""; 0]);
    // Alt+Enter imports the method.
    assert_eq!(importable(Language::Java, "package shop;", "makeOrder"), ["shop.data.Makers.makeOrder"]);
}

#[test]
fn a_kotlin_parameter_is_offered_with_its_type() {
    let written = |body: &str| offered(Language::Kotlin, "package shop", body);
    let all = ["order: Order shop.data.Order", "orderDto: OrderDto shop.api.OrderDto", "order: Order org.lib.Order"];
    for body in ["fun take(ord", "class Till(id: Long, private val ord", "class Till(ord"] {
        assert_eq!(written(body), all, "{body}");
    }
    assert_eq!(written("fun take(Ord"), Vec::<String>::new());
    assert_eq!(written("val ord"), Vec::<String>::new());
    assert_eq!(importable(Language::Kotlin, "package shop", "fun take(Order"), Vec::<String>::new());
}

#[test]
fn a_name_the_file_has_stands_for_nothing_else() {
    let imported = ["OrderDto shop.api.OrderDto", "Order org.lib.Order"];
    assert_eq!(offered(Language::Java, "package shop;\n\nimport org.lib.Order;", "Ord"), imported);
    let another = ["OrderDto shop.api.OrderDto"];
    assert_eq!(offered(Language::Java, "package shop;\n\nimport org.other.Order;", "Ord"), another);
    assert_eq!(offered(Language::Java, "package shop;\nclass Order {}", "Ord"), another);
}

#[test]
fn a_kotlin_file_is_offered_functions_and_properties_too() {
    let functions = ["orderWith shop.api.orderWith", "orderLimit shop.api.orderLimit", "orderOf org.lib.orderOf"];
    assert_eq!(offered(Language::Kotlin, "package shop", "ord"), functions);
    let types = ["Order shop.data.Order", "OrderDto shop.api.OrderDto", "Order org.lib.Order"];
    assert_eq!(offered(Language::Kotlin, "package shop", "val a: Ord"), types);
    assert_eq!(offered(Language::Kotlin, "package shop", "val a: ord"), Vec::<String>::new());
    assert_eq!(offered(Language::Kotlin, "package shop", "\"\"; order.ord"), Vec::<String>::new());
}

/// Run with `--release --ignored --nocapture`: what the names of a project of
/// 3,000 files in each language cost.
#[test]
#[ignore = "a measurement, not a check"]
fn the_cost_of_a_large_projects_names() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    let body: String = (0..60).map(|at| format!("    int member{at}(Order order) {{ return order.id + {at}; }}\n")).collect();
    for file in 0..3000 {
        let java = format!("package shop.p{file};\n\npublic class Order{file} {{\n{body}}}\n");
        std::fs::write(dir.path().join(format!("Order{file}.java")), java).unwrap();
        let kotlin = format!("package shop.k{file}\n\nclass OrderDto{file}\n\nfun order{file}() = 1\n");
        std::fs::write(dir.path().join(format!("OrderDto{file}.kt")), kotlin).unwrap();
    }
    let project = Project::open(dir.path().to_path_buf()).unwrap();
    let mut state = crate::free_members::FreeMembersState::default();
    state.observe(Some(dir.path()));
    for round in ["first", "again"] {
        state.tree_changed();
        let start = std::time::Instant::now();
        state.refresh(Language::Java, &project, true);
        let on_the_ui_thread = start.elapsed();
        state.read_now(Language::Java, &project);
        println!("read {round}: {on_the_ui_thread:?} on the UI thread, {:?} in all", start.elapsed());
    }
    let names = Names { free_members: &state.found(), library: None, path: Path::new("") };
    for (language, lines) in [(Language::Java, 0), (Language::Kotlin, 0), (Language::Java, 6000)] {
        let members = "    // a line of the class\n".repeat(lines);
        let head = format!("package shop;\n\nimport java.util.List;\n\nclass Shop {{\n{members}    ");
        let mut parser = IncrementalParser::new(language).unwrap();
        for word in ["Or", "Order1", "or", "ODt"] {
            let text = format!("{head}{word}\n}}\n");
            let tree = parser.parse(&text);
            let mut times: Vec<_> = (0..51)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let found = names.fitting(word, tree, &text, language, head.len());
                    (start.elapsed(), found.len())
                })
                .collect();
            times.sort_unstable();
            println!("{language:?}, {lines} lines, {word}: {:?}", times[25]);
        }
    }
}
