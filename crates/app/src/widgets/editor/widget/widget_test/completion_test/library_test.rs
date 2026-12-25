//! Members and functions of a library.

use fg_core::Language;
use syntax::{FreeMember, IncrementalParser, MemberKind, MemberStep, MemberView, TypeMember, Visibility};

use super::{known, labels, tree_of};
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::widget::completion_sources;

/// Knows `java.lang.String`, `java.lang.Object`, `java.util.List`,
/// `java.time.LocalDate` and `org.data.Repository`, whatever their arguments.
struct FakeLibrary;

impl FakeLibrary {
    fn told(type_name: &str) -> &'static [(&'static str, &'static str)] {
        match type_name.split('<').next().unwrap() {
            "java.lang.String" => &[("trim", "java.lang.String"), ("length", "int")],
            "java.lang.Object" => &[("hashCode", "int")],
            "java.util.List" => &[("size", "int"), ("reversed", "java.util.List<E>")],
            "java.time.LocalDate" => &[("getMonth", "java.time.Month"), ("atStartOfDay", "java.time.LocalDateTime")],
            "org.data.Repository" => &[("save", "E"), ("day", "java.time.LocalDate")],
            _ => &[],
        }
    }
}

impl fg_extension::TypeLibrary for FakeLibrary {
    fn has_type(&self, type_name: &str) -> bool {
        !Self::told(type_name).is_empty()
    }

    fn members(&self, _language_id: &str, type_name: &str, view: MemberView) -> Option<Vec<TypeMember>> {
        let told = Self::told(type_name).iter().filter(|_| view != MemberView::Static);
        let members = told.map(|(name, type_text)| TypeMember {
            name: name.to_string(),
            kind: MemberKind::Method,
            type_text: type_text.to_string(),
            params: Vec::new(),
            read_only: false,
            is_common: type_name == "java.lang.Object",
            lambda: None,
        });
        Some(members.collect())
    }

    fn member_type(&self, _language_id: &str, type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let (_, type_text) = Self::told(type_name).iter().find(|(name, _)| *name == step.name)?;
        let argument = type_name.split_once('<').map_or("?", |(_, rest)| rest.trim_end_matches('>'));
        Some((type_text.replace('E', argument), MemberView::Outside))
    }
}

/// Each type on the way is the project's or a library's.
#[test]
fn a_dot_offers_the_members_of_a_librarys_type() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "import java.time.LocalDate;\nclass Order extends Entity {\n    String name;\n    LocalDate day;\n}\n"),
        ("Entity.java", "class Entity {\n    long id;\n    public int hashCode() { return 1; }\n}\n"),
        ("Orders.java", "import org.data.Repository;\ninterface Orders extends Marker, Repository<Order> {\n    int count();\n}\n"),
        ("Marker.java", "interface Marker {\n    int marked();\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |body: &str, library: Option<&dyn fg_extension::TypeLibrary>| {
        let source = format!("import java.util.List;\nclass Shop {{\n    List<Order> all;\n    void run(Order order, Orders orders) {{\n        {body}.x;\n    }}\n}}\n");
        let receiver = body.rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let end = source.find(".x;").unwrap();
        let items = completion_sources::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, receiver, known(Some(&project), library))?;
        let state = CompletionState::open(0, items);
        Some(state.visible("", 0).into_iter().map(|item| item.label.clone()).collect::<Vec<_>>())
    };

    for (body, expected) in [
        ("order", &["id", "day", "name", "hashCode"][..]),
        ("order.name", &["trim", "length"]),
        ("order.name.trim()", &["trim", "length"]),
        // `Shop` does not import it.
        ("order.day", &["getMonth", "atStartOfDay"]),
        ("all", &["size", "reversed"]),
        ("all.reversed().get(0)", &["id", "day", "name", "hashCode"]),
        ("orders", &["day", "save", "count", "marked", "hashCode"]),
        ("orders.save(order)", &["id", "day", "name", "hashCode"]),
        ("orders.day()", &["getMonth", "atStartOfDay"]),
        ("this", &["all", "run", "hashCode"]),
    ] {
        assert_eq!(offered(body, Some(&FakeLibrary)).unwrap_or_default(), expected, "{body}");
    }
    assert_eq!(offered("order.name.length()", Some(&FakeLibrary)), None);
    assert_eq!(offered("order.name", None), None);
}

/// Its functions `same` and `other` give the type of the value they are given;
/// it only asks for that of `same`.
struct Generic;

impl fg_extension::TypeLibrary for Generic {
    fn has_type(&self, type_name: &str) -> bool {
        type_name.contains("Samples")
    }

    fn members(&self, _language_id: &str, _type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        None
    }

    fn member_type(&self, _language_id: &str, _type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let given = step.given.first()?.type_.as_ref()?;
        Some((given.type_name.clone(), MemberView::Outside))
    }

    fn depends_on_arguments(&self, _language_id: &str, _type_name: &str, step: &MemberStep) -> bool {
        step.name == "same"
    }
}

/// `Samples.same(order)` is an `Order` when the library says so.
#[test]
fn a_dot_after_a_call_follows_the_values_it_is_given() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Order.java", "class Order {\n    Customer customer;\n}\n"),
        ("Customer.java", "class Customer {\n    String name;\n}\n"),
        ("Base.java", "class Base {\n    Customer same(Order order) { return null; }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |head: &str, body: &str| {
        let source = format!("import org.data.Samples;\nimport static org.data.Samples.*;\n{head} {{\n    void run(Order order) {{\n        {body}.x;\n    }}\n}}\n");
        let end = source.find(".x;").unwrap();
        let items = completion_sources::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, "", known(Some(&project), Some(&Generic)))?;
        Some(labels(&items))
    };

    for (head, body, expected) in [
        ("class Shop", "Samples.same(order)", Some("customer")),
        ("class Shop", "Samples.same(order.customer)", Some("name")),
        ("class Shop", "Samples.same(Samples.same(order).customer)", Some("name")),
        ("class Shop", "Samples.same(() -> order)", Some("customer")),
        ("class Shop", "Samples.other(order)", None),
        ("class Shop", "Samples.same(nothing)", None),
        ("class Shop", "same(order)", Some("customer")),
        // What the class inherits hides what is imported.
        ("class Shop extends Base", "same(order)", Some("name")),
    ] {
        assert_eq!(offered(head, body), expected.map(|name| vec![name.to_string()]), "{head}: {body}");
    }
}

/// A project of both languages: each file's members in the words of the one
/// being edited, also through a type of the other language on the way.
#[test]
fn a_dot_goes_through_the_other_languages_files() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        (
            "Order.java",
            "import java.time.LocalDate;\nimport java.util.List;\npublic class Order extends Entity {\n    private Customer customer;\n    public Customer getCustomer() { return customer; }\n    public LocalDate getDay() { return null; }\n    public String getName() { return null; }\n    public List<Line> getLines() { return null; }\n    public static Order create() { return null; }\n}\n",
        ),
        ("Line.java", "public class Line {\n    public Order getOrder() { return null; }\n}\n"),
        ("Entity.kt", "open class Entity(val id: Long) {\n    var note: String = \"\"\n}\n"),
        (
            "Customer.kt",
            "class Customer(val last: Order) {\n    val untyped = last.customer\n    val seen = last.day\n    companion object {\n        fun nobody(): Customer = TODO()\n    }\n}\n",
        ),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, source: String| {
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let library: Option<&dyn fg_extension::TypeLibrary> = Some(&FakeLibrary);
        let items = completion_sources::dot_completion_candidates(language, &tree, &source, end, receiver, known(Some(&project), library))?;
        Some(labels(&items.into_iter().filter(|item| !item.is_common).collect::<Vec<_>>()))
    };
    let kotlin = |body: &str| offered(Language::Kotlin, format!("class Shop {{\n    fun run(order: Order, customer: Customer) {{\n        {body}.x\n    }}\n}}\n"));
    let java = |body: &str| offered(Language::Java, format!("class Shop {{\n    void run(Order order, Customer customer) {{\n        {body}.x;\n    }}\n}}\n"));

    let of_order: &[&str] = &["customer", "day", "id", "lines", "name", "note"];
    let of_customer: &[&str] = &["last", "seen", "untyped"];
    for (body, expected) in [
        ("order", of_order),
        ("order.customer", of_customer),
        ("order.getCustomer()", of_customer),
        ("order.customer.last", of_order),
        ("order.customer.untyped", of_customer),
        ("order.lines.first().order", of_order),
        ("order.lines.map { it.order }.first()", of_order),
        ("Order", &["create"]),
        ("Order.create()", of_order),
        // `Shop` does not import it.
        ("order.day", &["atStartOfDay", "getMonth"]),
    ] {
        assert_eq!(kotlin(body).unwrap_or_default(), expected, "{body}");
    }

    let of_order: &[&str] = &["getCustomer", "getDay", "getId", "getLines", "getName", "getNote", "setNote"];
    let of_customer: &[&str] = &["getLast", "getSeen", "getUntyped"];
    for (body, expected) in [
        ("customer", of_customer),
        ("customer.getLast()", of_order),
        // Its value is written in Kotlin.
        ("customer.getUntyped()", of_customer),
        ("customer.getSeen()", &["atStartOfDay", "getMonth"]),
        ("order.getNote()", &["length", "trim"]),
        ("Customer", &["Companion"]),
        ("Customer.Companion", &["nobody"]),
        ("Customer.Companion.nobody()", of_customer),
        ("customer.last", &[]),
    ] {
        assert_eq!(java(body).unwrap_or_default(), expected, "{body}");
    }
}

/// A library whose functions have to be imported: `invoke` and two `copy` of
/// its `Http`.
struct Dsl;

impl Dsl {
    fn told(type_name: &str) -> &'static [(&'static str, &'static str)] {
        match type_name {
            "org.web.Http" => &[
                ("url", "org.web.Url"),
                ("org.web.invoke", "org.web.HttpDsl"),
                ("org.old.copy", "org.web.Url"),
                ("org.web.copy", "org.web.Http"),
                ("org.web.url", "org.web.Http"),
            ],
            "org.web.Paint" => &[("org.web.plus", "org.web.Paint"), ("org.web.getValue", "org.web.Url"), ("org.web.setValue", "org.web.Url")],
            "org.web.HttpDsl" => &[("csrf", "org.web.Url"), ("org.web.token", "org.web.Url")],
            "org.web.Url" => &[("host", "")],
            _ => &[],
        }
    }

    pub(super) fn member(name: &str) -> TypeMember {
        TypeMember {
            name: name.to_string(),
            kind: MemberKind::Method,
            type_text: String::new(),
            params: Vec::new(),
            read_only: false,
            is_common: false,
            lambda: None,
        }
    }
}

impl fg_extension::TypeLibrary for Dsl {
    fn has_type(&self, type_name: &str) -> bool {
        !Self::told(type_name).is_empty()
    }

    fn members(&self, _language_id: &str, type_name: &str, _view: MemberView) -> Option<Vec<TypeMember>> {
        Some(Self::told(type_name).iter().filter(|(name, _)| !name.contains('.')).map(|(name, _)| Self::member(name)).collect())
    }

    fn member_type(&self, _language_id: &str, type_name: &str, step: &MemberStep) -> Option<(String, MemberView)> {
        let (_, type_text) = Self::told(type_name).iter().find(|(name, _)| *name == step.name)?;
        Some((type_text.to_string(), MemberView::Outside))
    }

    fn extending(&self, _language_id: &str, type_name: &str, name: Option<&str>) -> Vec<FreeMember> {
        let told = Self::told(type_name).iter().filter_map(|(qualified_name, _)| {
            let (_, own) = qualified_name.rsplit_once('.')?;
            Some(FreeMember {
                member: Self::member(own),
                extends: vec![type_name.to_string()],
                receiver: String::new(),
                type_parameters: Vec::new(),
                qualified_name: qualified_name.to_string(),
                visibility: Visibility::Everywhere,
                holder: None,
            })
        });
        told.filter(|free| name.is_none_or(|name| free.member.name == name)).collect()
    }
}

#[test]
fn a_dot_goes_through_the_functions_a_library_has_to_import() {
    test_support::install_grammars();
    let offered = |imports: &str, body: &str| {
        let source = format!("package shop\n\nimport org.web.Http\n{imports}\nclass Shop {{\n    fun run(http: Http) {{\n        {body}\n    }}\n}}\n");
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        let end = source.find(".x").unwrap();
        let receiver = source[..end].rsplit(|c: char| !c.is_alphanumeric()).next().unwrap();
        let items = completion_sources::dot_completion_candidates(Language::Kotlin, &tree, &source, end, receiver, known(None, Some(&Dsl)));
        let items = items.unwrap_or_default().into_iter();
        items.map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect::<Vec<_>>()
    };

    // A member of the type's own is the one meant.
    let of_http = ["url", "invoke (org.web.invoke)", "copy (org.old.copy)", "copy (org.web.copy)"];
    assert_eq!(offered("", "http.x"), of_http);
    // One at hand hides the others of its name.
    assert_eq!(offered("import org.web.copy\n", "http.x"), ["url", "copy", "invoke (org.web.invoke)"]);
    assert_eq!(offered("import org.web.*\n", "http.x"), ["url", "invoke", "copy"]);
    for (imports, body, expected) in [
        ("import org.web.copy", "http.copy().x", &["url", "copy", "invoke (org.web.invoke)"][..]),
        ("import org.old.copy", "http.copy().x", &["host"]),
        ("import org.web.invoke", "http { this.x }", &["csrf", "token (org.web.token)"]),
        // Also before its import is there.
        ("", "http { this.x }", &["csrf", "token (org.web.token)"]),
        ("import org.web.invoke", "http { csrf().x }", &["host"]),
        ("import org.web.invoke", "http { token().x }", &["host"]),
        ("", "http.missing().x", &[]),
    ] {
        assert_eq!(offered(imports, body), expected, "{imports}: {body}");
    }
}

#[test]
fn a_function_that_extends_a_type_can_be_imported_where_it_is_called() {
    test_support::install_grammars();
    let offered = |imports: &str, body: &str| {
        let marked = format!("package shop\n\nimport org.web.Http\n{imports}\nclass Shop {{\n    fun run(http: Http, paint: org.web.Paint) {{\n        {body}\n    }}\n}}\n");
        let byte = marked.find('|').unwrap();
        let source = marked.replacen('|', "", 1);
        let mut parser = IncrementalParser::new(Language::Kotlin).unwrap();
        let tree = parser.parse(&source).clone();
        crate::widgets::editor::widget::import_offers::extension_imports(Language::Kotlin, &tree, &source, byte, known(None, Some(&Dsl)))
    };
    for (imports, body, expected) in [
        ("", "http.|copy()", &["org.old.copy", "org.web.copy"][..]),
        ("", "|http { csrf() }", &["org.web.invoke"]),
        ("import org.web.invoke", "http { |token() }", &["org.web.token"]),
        // It has one already.
        ("import org.web.copy", "http.|copy()", &[]),
        ("import org.web.invoke", "|http { csrf() }", &[]),
        ("", "http.|url", &[]),
        ("", "|http.copy()", &[]),
        ("", "missing.|copy()", &[]),
        ("", "paint |+ 1", &["org.web.plus"]),
        ("", "paint |- 1", &[]),
        ("", "var own |by paint", &["org.web.getValue", "org.web.setValue"]),
        ("import org.web.getValue", "var own |by paint", &["org.web.setValue"]),
        ("import org.web.getValue", "val own |by paint", &[]),
    ] {
        assert_eq!(offered(imports, body), expected, "{imports}: {body}");
    }
}

#[test]
fn a_word_alone_is_offered_what_each_this_around_it_has() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("Store.java", "class Store {\n    protected Order last;\n    private int hidden;\n    static int COUNT;\n    Order findLast(int id) { return null; }\n    void close() { }\n}\n"),
        ("Order.java", "class Order {\n    int total;\n    void close(int by) { }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let offered = |language: Language, source: String| {
        let mut parser = IncrementalParser::new(language).unwrap();
        let tree = parser.parse(&source).clone();
        let byte = source.find("xx").unwrap();
        let items = crate::widgets::editor::widget::completion_sources::implicit_members(language, &tree, &source, byte, known(Some(&project), Some(&Dsl))).into_iter();
        items.map(|item| item.label + &item.import.map_or(String::new(), |import| format!(" ({import})"))).collect::<Vec<_>>()
    };

    let java = |member: &str| offered(Language::Java, format!("class Shop extends Store {{\n    int own;\n    {member}\n}}\n"));
    assert_eq!(java("void run() {\n        xx\n    }"), ["own", "run", "last", "COUNT", "findLast", "close"]);
    assert_eq!(java("void run(xx order) { }"), Vec::<String>::new());

    let kotlin = |body: &str| {
        offered(Language::Kotlin, format!("import org.web.Http\nimport org.web.invoke\n\nclass Till(val http: Http) : Store() {{\n    fun run(order: Order) {{\n        {body}\n    }}\n}}\n"))
    };
    // `COUNT` is no value's: it is told apart from what the store has.
    let of_till = ["http", "run", "last", "findLast", "close", "COUNT"];
    assert_eq!(kotlin("xx"), of_till);
    assert_eq!(kotlin("http { xx }"), [&["csrf", "token (org.web.token)"][..], &of_till].concat());
    // Without its import `http { }` is no call, so what is in it brings it.
    let without = offered(Language::Kotlin, "import org.web.Http\n\nclass Till(val http: Http) {\n    fun run() { http { xx } }\n}\n".to_string());
    assert_eq!(without, ["csrf (org.web.invoke)", "token (org.web.token)", "http", "run"]);
    // The nearest one's `close` is the one meant.
    assert_eq!(kotlin("order.apply { xx }"), [&["total", "close"][..], &of_till[..4], &["COUNT"]].concat());
}

/// `@Nested` tests, objects made in place and static methods: what the types
/// around have, and what those extend, is there too.
#[test]
fn a_word_in_a_nested_type_is_offered_what_the_types_around_it_have() {
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    for (name, source) in [
        ("WebTest.java", "class WebTest implements Limits {\n    protected Mvc mvc;\n    protected static int PORT;\n    static Mvc open() { return null; }\n    enum Mode { FAST }\n}\n"),
        ("Limits.java", "interface Limits {\n    int LOW = 1;\n    static void check() { }\n}\n"),
        ("Mvc.java", "class Mvc {\n    Mvc perform(int id) { return this; }\n}\n"),
        ("Page.kt", "open class Page {\n    val title = \"\"\n    companion object {\n        const val SIZE = 20\n        fun first(): Mvc = Mvc()\n    }\n}\n"),
    ] {
        std::fs::write(dir.path().join(name), source).unwrap();
    }
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let parsed = |language: Language, source: &str| {
        let byte = source.find("xx").unwrap();
        (IncrementalParser::new(language).unwrap().parse(source).clone(), byte)
    };
    let alone = |language: Language, source: String| {
        let (tree, byte) = parsed(language, &source);
        let items = crate::widgets::editor::widget::completion_sources::implicit_members(language, &tree, &source, byte, known(Some(&project), None)).into_iter();
        items.map(|item| item.label).collect::<Vec<_>>()
    };

    let java = |member: &str| alone(Language::Java, format!("class ShopTest extends WebTest {{\n    int own;\n    {member}\n}}\n"));
    let of_test = ["own", "mvc", "PORT", "open", "LOW", "Mode"];
    assert_eq!(java("class Paid { void run() { xx } }"), [&["run"][..], &of_test[..5], &["Paid", "Mode"]].concat());
    // Of a type without a value of the one around it.
    assert_eq!(java("static class Paid { void run() { xx } }"), ["run", "Paid", "PORT", "open", "Mode", "LOW"]);
    assert_eq!(java("static void run() { xx }"), ["run", "PORT", "open", "Mode", "LOW"]);

    // Only from inside the type can its `private` ones be named.
    assert_eq!(java("private static int kept; void run() { xx }")[..3], ["own", "kept", "run"]);
    assert_eq!(java("private static int kept; static void run() { xx }")[..2], ["kept", "run"]);
    assert_eq!(java("private static int kept; static class Paid { void run() { xx } }")[..2], ["run", "kept"]);

    let kotlin = |member: &str| alone(Language::Kotlin, format!("class Till : Page() {{\n    val own = 1\n    {member}\n}}\n"));
    assert_eq!(kotlin("fun run() { xx }"), ["own", "run", "title", "SIZE", "first"]);
    assert_eq!(kotlin("inner class Paid { fun pay() { xx } }"), ["pay", "own", "title", "Paid", "SIZE", "first"]);
    assert_eq!(kotlin("companion object { fun open() { xx } }"), ["open", "SIZE", "first"]);

    // After a dot, and in the parameters popup.
    let after_dot = |language: Language, source: String| {
        let (tree, byte) = parsed(language, &source);
        let line = &source[..byte - 1];
        let receiver = &line[line.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |at| at + 1)..];
        let items = completion_sources::dot_completion_candidates(language, &tree, &source, byte - 1, receiver, known(Some(&project), None));
        items.unwrap_or_default().into_iter().filter(|item| !item.is_common).map(|item| item.label).collect::<Vec<_>>()
    };
    let java = |body: &str| after_dot(Language::Java, format!("class ShopTest extends WebTest {{\n    class Paid {{ void run() {{ {body} }} }}\n}}\n"));
    assert_eq!(java("mvc.xx"), ["perform"]);
    assert_eq!(java("open().perform(1).xx"), ["perform"]);
    assert_eq!(java("ShopTest.xx"), ["Paid", "PORT", "open", "Mode", "LOW"]);
    let kotlin = |body: &str| after_dot(Language::Kotlin, format!("class Till : Page() {{\n    inner class Paid {{ fun run() {{ {body} }} }}\n}}\n"));
    assert_eq!(kotlin("first().xx"), ["perform"]);
    // Kotlin does not hand down what a companion has.
    assert_eq!(kotlin("Till.xx"), ["Paid"]);
}

/// `T` of a type in another file is told by a name that only the edited file's
/// `import java.time.*` puts in a package.
#[test]
fn a_type_argument_of_a_whole_package_imported_is_found() {
    struct Dates;
    impl fg_extension::TypeLibrary for Dates {
        fn has_type(&self, type_name: &str) -> bool {
            type_name == "java.time.LocalDate"
        }
        fn members(&self, _: &str, type_name: &str, _: MemberView) -> Option<Vec<syntax::TypeMember>> {
            let day = syntax::TypeMember {
                name: "day".to_string(),
                kind: syntax::MemberKind::Field,
                type_text: "int".to_string(),
                params: Vec::new(),
                read_only: true,
                is_common: false,
                lambda: None,
            };
            self.has_type(type_name).then(|| vec![day])
        }
        fn member_type(&self, _: &str, _: &str, _: &fg_extension::MemberStep) -> Option<(String, MemberView)> {
            None
        }
    }
    test_support::install_grammars();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("Reply.java"), "package shop;\npublic class Reply<T> {\n    public T data;\n}\n").unwrap();
    let project = fg_core::Project::open(dir.path().to_path_buf()).unwrap();
    let found = |import: &str| {
        let source = format!("package shop;\nimport {import};\nclass Till {{\n    void run(Reply<LocalDate> reply) {{\n        reply.data.x;\n    }}\n}}\n");
        let end = source.find(".x;").unwrap();
        let items = completion_sources::dot_completion_candidates(Language::Java, &tree_of(&source), &source, end, "data", known(Some(&project), Some(&Dates)));
        labels(&items.unwrap_or_default())
    };
    assert_eq!(found("java.time.*"), ["day"]);
    assert_eq!(found("java.time.LocalDate"), ["day"]);
    assert_eq!(found("java.util.*"), Vec::<String>::new());
}
