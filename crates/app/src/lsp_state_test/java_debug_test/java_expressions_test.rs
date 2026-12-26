//! Expressions, watches and variables in a paused Java frame.

use std::time::{Duration, Instant};

use super::{LOOP, POM, Session};
use crate::debug_state::SlowWatch;

/// 0-indexed line 9 is in the loop.
const EXPRESSIONS: &str = r#"package com.example;
import java.util.ArrayList;
import java.util.List;
public class Main {
    static int calls;
    public static void main(String[] args) {
        List<String> names = new ArrayList<>(List.of("ana"));
        for (int i = 0; i < 40; i++) {
            String name = "turn " + i;
            System.out.println(name + names.size());
        }
        System.out.println("calls: " + calls);
    }
    static int slow() throws Exception {
        Thread.sleep(300);
        return ++calls;
    }
    static int endless() {
        while (true) calls++;
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_evaluates_expressions_and_watches() {
    let mut session = Session::open(
        "maven",
        &[("pom.xml", POM), ("src/main/java/com/example/Main.java", EXPRESSIONS)],
        "src/main/java/com/example/Main.java",
        9,
    );
    session.watches = vec!["i * 10".to_string(), "slow()".to_string(), "nothing".to_string()];
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    session.wait_for_pause_at(9);

    assert_eq!(session.watched("i * 10").unwrap().value, "0");
    assert_eq!(session.watched("slow()").unwrap().value, "1");
    let error = session.watched("nothing").unwrap_err();
    assert!(error.contains("nothing cannot be resolved"), "{error}");

    for (expression, value, kind) in [
        ("i + 5", "5", "int"),
        ("name.toUpperCase()", "\"TURN 0\"", "String"),
        ("(Object) null", "null", "null"),
        ("names.stream().map(n -> n + \"!\").toList().get(0)", "\"ana!\"", "String"),
    ] {
        let result = session.evaluate(expression).unwrap_or_else(|error| panic!("{expression}: {error}"));
        assert_eq!((result.value.as_str(), result.kind.as_str()), (value, kind), "{expression}");
    }
    // What it throws is its value.
    let thrown = session.evaluate("names.get(7)").unwrap();
    assert!(thrown.kind == "IndexOutOfBoundsException" && thrown.value.contains("Index 7 out of bounds"), "{thrown:?}");
    assert_eq!(session.evaluate("names.clear()").unwrap().value, "(void)");
    let emptied = session.evaluate("names").unwrap();
    assert!(emptied.value.ends_with("size=0"), "{emptied:?}");

    // An assignment shows in the variables and the watches.
    session.evaluate("i = 3").unwrap();
    session.wait("the new value", |s| {
        let mut shown = s.debug.variables().iter().flat_map(|group| &group.variables);
        shown.any(|variable| variable.name == "i" && variable.value == "3")
            && matches!(s.debug.watched("i * 10"), Some(Ok(value)) if value.value == "30")
    });
    // (Eclipse's evaluator takes an array's `{…}` for a block of statements.)
    let array = session.evaluate("java.util.stream.IntStream.of(4, 5).toArray()").unwrap();
    let elements = session.children_of(&array);
    assert_eq!(elements.iter().map(|element| element.value.as_str()).collect::<Vec<_>>(), ["4", "5"]);

    // java-debug holds a step back until `slow()` is over: none is lost.
    session.watches = vec!["slow()".to_string()];
    for line in [7, 8, 9, 7, 8, 9] {
        session.debug.step_over();
        session.wait("the step", |s| s.debug.paused_location().is_some_and(|(_, at)| at == line));
        session.wait("the variables", |s| !s.debug.variables_loading());
        // Into `slow()`, unless the machine is a busy one.
        let asked_at = Instant::now();
        while asked_at.elapsed() < Duration::from_millis(150) {
            session.frame();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    session.doc.breakpoints.clear();
    session.frame();
    session.continue_to_the_end();
    let output = session.build.output();
    assert!(output.contains("turn 40\n") && output.contains("turn 50\n") && !output.contains("turn 20\n"), "{output}");
}

/// 0-indexed line 14 is where it pauses.
const OBJECTS: &str = r#"package com.example;
public class Main {
    record Customer(String name, int age) {}
    static class Base { int inherited = 7; }
    static class Order extends Base {
        int id = 42;
        Customer customer = new Customer("ana", 30);
        @Override public String toString() {
            System.out.println("toString ran");
            return "order " + id;
        }
    }
    static class Shop extends Base {
        void sell(Order order, int[] sizes) { int local = order.id + this.last.id + inherited + sizes.length;
            Runnable later = () -> System.out.println(local + order.customer.name());
            later.run();
        }
        Order last = new Order();
    }
    public static void main(String[] args) {
        new Shop().sell(new Order(), new int[] {4, 5});
    }
}
"#;

/// What hovering shows, found with the names the Java extension gives.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_finds_the_variable_under_the_pointer() {
    let file = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (file, OBJECTS)], file, 14);
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    session.wait_for_pause_at(14);
    session.wait_for_variable("order");

    assert_eq!(session.point_at("int local").as_deref(), Some("local: 93"));
    assert_eq!(session.point_at("last.id + inherited").as_deref(), Some("inherited: 7"));
    let last = session.point_at("this.last").unwrap();
    assert!(last.starts_with("last: ") && last.contains("Order@"), "{last}");
    let order = session.point_at("order.id").unwrap();
    assert!(order.starts_with("order: ") && order.contains("Order@"), "its fields take a click: {order}");

    let mut objects = session.debug.variables().iter().flat_map(|group| &group.variables);
    let order = objects.find(|variable| variable.name == "order").unwrap().clone();
    session.children_of(&order);
    assert_eq!(session.point_at("order.id").as_deref(), Some("id: 42"));
    session.doc.breakpoints.clear();
    session.frame();
    session.continue_to_the_end();
    let output = session.build.output();
    assert_eq!(output.matches("toString ran").count(), 1, "only the click's: {output}");
}

/// It pauses at the 0-indexed lines 26, in an anonymous class, and 19, in a class
/// that is two deep.
const AROUND: &str = r#"package com.example;
public class Main {
    static class Order {
        int id = 42;
        @Override public String toString() {
            System.out.println("toString ran");
            return "order " + id;
        }
    }
    static class Late { static { System.out.println("Late is ready"); } static int unset = 1; static final int FIXED = 9; }
    static class Shop {
        static int count = 5;
        static String title = "tea";
        static Order first = new Order();
        static Order none;
        String name = "shop";
        class Desk {
            int left = 3;
            class Drawer { void open(int[] empty) {
                System.out.println(name + left + empty.length + Shop.this.name);
            } }
        }
        void sell(Order order, String text, int[] sizes) {
            int half = sizes.length / 2;
            Runnable later = new Runnable() {
                public void run() {
                    System.out.println(count + title + first.id + none + order.id + text + half + sizes.length + name + Shop.count);
                    System.out.println(Late.FIXED + Late.unset);
                }
            };
            later.run();
            new Desk().new Drawer().open(new int[0]);
        }
    }
    public static void main(String[] args) {
        new Shop().sell(new Order(), "x".repeat(2), new int[] {4, 5, 6});
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_finds_static_captured_and_outer_variables() {
    let file = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (file, AROUND)], file, 26);
    session.doc.breakpoints.insert(19, fg_core::Breakpoint::default());
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    session.wait_for_pause_at(26);
    session.wait_for_variable("this");
    for (text, expected) in [
        ("println(count", "count: 5"),
        ("Shop.count", "count: 5"),
        ("+ title", "title: \"tea\""),
        ("+ none", "none: null"),
        ("+ text", "text: \"xx\""),
        ("+ half", "half: 1"),
        ("half + sizes.length", "length: 3"),
        ("sizes.length + name", "name: \"shop\""),
        ("println(Late.FIXED", "FIXED: 9"),
    ] {
        assert_eq!(session.point_at(text).as_deref(), Some(expected), "{text}");
    }
    for (text, name) in [("title + first", "first: "), ("title + first.id", "first: "), ("none + order", "order: ")] {
        let shown = session.point_at(text).unwrap();
        assert!(shown.starts_with(name) && shown.contains("Order@"), "its toString() takes a click: {shown}");
    }
    assert_eq!(session.point_at("+ Late.unset"), None);
    let output = session.build.output();
    assert!(!output.contains("toString ran") && !output.contains("Late is ready"), "{output}");

    session.debug.continue_();
    session.wait_for_pause_at(19);
    session.wait_for_variable("this");
    for (text, expected) in [
        ("println(name", "name: \"shop\""),
        ("name + left", "left: 3"),
        ("+ empty.length", "length: 0"),
        ("Shop.this.name", "name: \"shop\""),
    ] {
        assert_eq!(session.point_at(text).as_deref(), Some(expected), "{text}");
    }
    let shop = session.point_at("Shop.this").unwrap();
    assert!(shop.starts_with("Shop.this: ") && shop.contains("Shop@"), "{shop}");
    session.continue_to_the_end();
}

/// It cannot be cut short, but it blocks the program only once.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_skips_a_watch_that_never_ends_after_the_first_time() {
    let mut session = Session::open(
        "maven",
        &[("pom.xml", POM), ("src/main/java/com/example/Main.java", EXPRESSIONS)],
        "src/main/java/com/example/Main.java",
        9,
    );
    session.watches = vec!["endless()".to_string(), "i * 10".to_string()];
    let start = |session: &mut Session| {
        let port = session.debug_port();
        let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
        session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
        session.wait_for_pause_at(9);
        port
    };
    let port = start(&mut session);
    session.wait("the time limit", |s| s.debug.slow_watch("endless()") == Some(SlowWatch::Running));
    session.wait("the variables", |s| !s.debug.variables().is_empty());
    session.debug.step_over();
    let stepped_at = Instant::now();
    while stepped_at.elapsed() < Duration::from_secs(2) {
        session.frame();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!session.debug.is_paused(), "the step is held back");
    assert_eq!(session.debug.take_notices(), [fg_i18n::msg::debug_still_evaluating("endless()")]);
    session.stop_leaving_nothing_behind(port);

    let port = start(&mut session);
    assert_eq!(session.watched("i * 10").unwrap().value, "0");
    for line in [7, 8, 9] {
        session.debug.step_over();
        session.wait("the step", |s| s.debug.paused_location().is_some_and(|(_, at)| at == line));
    }
    assert_eq!(session.watched("i * 10").unwrap().value, "10");
    assert_eq!(session.debug.slow_watch("endless()"), Some(SlowWatch::Skipped));
    session.stop_leaving_nothing_behind(port);
}

/// 0-indexed line 11 is where it pauses, then in the one line of `twice`.
const COMPLETED: &str = r#"package com.example;
import java.util.ArrayList;
import java.util.List;
public class Main {
    record Customer(String name, int age) {}
    private int total = 7;
    private Customer customer = new Customer("ana", 30);
    int sell(String order, int[] sizes) {
        List<String> names = new ArrayList<>();
        for (int i = 0; i < 2; i++) {
            String name = order + i;
            names.add(name);
        }
        return twice(names.size());
    }
    static int twice(int once) { return once * 2; }
    public static void main(String[] args) {
        System.out.println(new Main().sell("tea", new int[] {4, 5}));
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_completes_an_expression() {
    let file = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (file, COMPLETED)], file, 11);
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    session.wait_for_pause_at(11);

    for (typed, rest, label, text) in [
        ("na", "", "name : String", "name"),
        ("i > 1 && to", "", "total : int", "total"),
        ("name.", "", "charAt(int index) : char", "charAt()"),
        ("names.get(0).sub", " + 1", "substring(int beginIndex) : String", "substring()"),
        ("this.customer.", "", "age() : int", "age()"),
        ("names.stream().map(x -> x.le", ")", "length() : int", "length()"),
        ("sizes.", "", "length : int", "length"),
        ("new ArrayL", "", "ArrayList - java.util", "ArrayList"),
        ("java.util.Has", "", "HashMap - java.util", "java.util.HashMap"),
        ("java.ut", "", "java.util", "java.util"),
    ] {
        let offered = session.completions(typed, rest);
        let found = offered.iter().any(|target| target.label == label && target.text == text);
        assert!(found, "{typed}: {:?}", offered.iter().take(20).collect::<Vec<_>>());
    }
    let mut likeliest = session.completions("n", "");
    likeliest.sort_by(|a, b| (&a.sort_text, &a.text).cmp(&(&b.sort_text, &b.text)));
    let likeliest: Vec<&str> = likeliest.iter().take(4).map(|target| target.text.as_str()).collect();
    assert_eq!(likeliest, ["name", "names", "notify()", "notifyAll()"]);
    assert_eq!(session.completions("\"na", "\""), [], "in a string");

    // It looks from the next line, i.e. after a method written in one: the
    // field adds the frame's variables.
    session.doc.breakpoints = [(15, fg_core::Breakpoint::default())].into();
    session.frame();
    session.debug.continue_();
    session.wait_for_pause_at(15);
    session.wait_for_variable("once");
    let offered = session.completions("o", "");
    assert!(!offered.is_empty() && offered.iter().all(|target| target.text != "once"), "{:?}", offered.first());
}

/// java-debug has to know which one's class path an expression is of.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_evaluates_in_a_class_that_two_modules_have() {
    let module = |name: &str| {
        POM.replace("<artifactId>not-the-folder-name</artifactId>", &format!("<artifactId>{name}</artifactId>"))
    };
    let parent = "<project><modelVersion>4.0.0</modelVersion><groupId>com.example</groupId><artifactId>parent</artifactId>\
                  <version>1</version><packaging>pom</packaging><modules><module>one</module><module>two</module></modules></project>";
    let (one, two) = (module("one"), module("two"));
    let file = "two/src/main/java/com/example/Main.java";
    let files = [("pom.xml", parent), ("one/pom.xml", &one), ("two/pom.xml", &two), (file, LOOP), ("one/src/main/java/com/example/Main.java", LOOP)];
    let mut session = Session::open("maven", &files, file, 4);
    // The one that comes second is run.
    session.file = Some(session.dir.path().join(file));
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), file: Some(file.into()), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    session.wait_for_pause_at(4);
    assert_eq!(session.evaluate("i + 40").map(|value| value.value), Ok("40".to_string()));
    session.doc.breakpoints.clear();
    session.frame();
    session.continue_to_the_end();
}
