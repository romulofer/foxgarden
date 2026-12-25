//! Debugging real programs end to end: the build panel compiles and starts
//! them, they reach the session through `debug_relay`, and a real jdt.ls with
//! java-debug drives them.
//!
//! `#[ignore]`d for the same reasons every real-server test is: they need a
//! real jdtls (with its java-debug jar beside it) and JDK 21, plus real `mvn`
//! and `gradle` on `PATH`. Run with `--ignored`, `FOXGARDEN_JDTLS`/
//! `FOXGARDEN_JDTLS_JAVA_HOME` set as for the others.

use super::*;
use crate::debug_state::{DebugState, DebugStatus, Found, SlowWatch, VariableEntry, Wanted};
use crate::panels::build_panel::BuildState;

const POM: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>not-the-folder-name</artifactId>
  <version>1.0.0</version>
  <properties>
    <maven.compiler.release>17</maven.compiler.release>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.11.3</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
</project>
"#;

const BUILD_GRADLE: &str = r#"plugins { id 'java' }
repositories { mavenCentral() }
dependencies {
    testImplementation 'org.junit.jupiter:junit-jupiter:5.11.3'
    testRuntimeOnly 'org.junit.platform:junit-platform-launcher'
}
test { useJUnitPlatform() }
"#;

/// Gradle refuses a project named after a temporary folder's leading dot.
const SETTINGS_GRADLE: (&str, &str) = ("settings.gradle", "rootProject.name = 'fixture'\n");

const MAIN: &str = r#"package com.example;
public class Main {
    public static void main(String[] args) {
        System.out.println("fixture running");
        System.out.println("fixture done");
    }
}
"#;

/// The breakpoint goes on `int sum`, 0-indexed line 7.
const CALC_TEST: &str = r#"package com.example;

import org.junit.jupiter.api.Test;

class CalcTest {
    @Test
    void adds() {
        int sum = 1 + 1;
        System.out.println("sum is " + sum);
    }

    @Test
    void subtracts() {
        System.out.println("not asked for");
    }
}
"#;

struct Session {
    dir: tempfile::TempDir,
    doc: Document,
    /// Breakpoints of a file that has no tab.
    closed: Option<(std::path::PathBuf, fg_core::Breakpoints)>,
    watches: Vec<String>,
    /// The exceptions to pause on.
    exceptions: Vec<&'static str>,
    /// Of those, the only classes to pause on.
    exception_classes: Vec<&'static str>,
    settings: LspSettings,
    lsp: LspState,
    debug: DebugState,
    build: BuildState,
    tool: fg_extension::BuildToolHandle,
}

impl Session {
    /// A project of `files` with `open` the only tab, its language server up if
    /// that is a Java file.
    fn open(tool: &str, files: &[(&str, &str)], open: &str, breakpoint: usize) -> Self {
        test_support::install_grammars();
        let binary = real_server_binary("FOXGARDEN_JDTLS", "jdtls-1.60.0/bin/jdtls");
        let dir = test_support::tempdir();
        for (path, content) in files {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        }
        let mut doc = Document::open(dir.path().join(open), test_support::languages()).expect("open the fixture");
        doc.breakpoints.insert(breakpoint, fg_core::Breakpoint::default());
        let mut settings = LspSettings {
            enabled: true,
            ..Default::default()
        }
        .with_binary("jdtls", &binary.display().to_string());
        *settings.runtime_home_mut("jdtls") = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").unwrap_or_default();
        let mut lsp = LspState::default();
        let is_served = open.ends_with(".java");
        if is_served {
            sync_until_java_ready(&mut lsp, &settings, dir.path(), &mut doc, test_support::languages());
        } else {
            let docs = std::slice::from_mut(&mut doc);
            assert_eq!(lsp.sync(&settings, Some(dir.path()), docs, test_support::languages(), &noop_waker()), [""; 0]);
        }
        // java-debug finds a paused frame's source file only once the project
        // is imported.
        let deadline = Instant::now() + Duration::from_secs(90);
        while is_served && !matches!(lsp.servers.get("jdtls"), Some(Slot::Ready { service_ready: true, .. })) {
            let _ = lsp.sync(&settings, Some(dir.path()), std::slice::from_mut(&mut doc), test_support::languages(), &noop_waker());
            assert!(Instant::now() < deadline, "jdtls never finished importing the fixture");
            std::thread::sleep(Duration::from_millis(10));
        }
        Self {
            dir,
            doc,
            closed: None,
            watches: Vec::new(),
            exceptions: Vec::new(),
            exception_classes: Vec::new(),
            settings,
            lsp,
            debug: DebugState::default(),
            build: BuildState::default(),
            tool: test_support::languages().build_tool(tool).expect("the spring extension contributes it"),
        }
    }

    fn debug_port(&mut self) -> u16 {
        let project = fg_core::Project::open(self.dir.path().to_path_buf()).expect("open the fixture");
        let files = crate::debug_state::files_to_stand_in_for(&project, test_support::languages(), &self.tool);
        self.debug
            .start(&mut self.lsp, test_support::languages(), &self.tool, self.dir.path(), files, noop_waker())
            .expect("nothing else is debugged")
    }

    /// What `app.rs` does every frame.
    fn frame(&mut self) {
        let docs = std::slice::from_mut(&mut self.doc);
        let _ = self.lsp.sync(&self.settings, Some(self.dir.path()), docs, test_support::languages(), &noop_waker());
        self.build.poll();
        self.debug.reach_server(&mut self.lsp);
        let filters = self.exceptions.iter().map(|filter| filter.to_string()).collect();
        let chosen = fg_extension::ExceptionChoice { filters, classes: self.exception_classes.iter().map(|class| class.to_string()).collect() };
        self.debug.pause_on(&mut self.lsp, test_support::languages(), chosen);
        let closed = self.closed.iter().map(|(path, breakpoints)| (path.as_path(), breakpoints));
        let breakpoints = closed.chain([(self.doc.path.as_path(), &self.doc.breakpoints)]);
        self.debug.poll(test_support::languages(), breakpoints.clone());
        self.debug.sync_breakpoints(test_support::languages(), breakpoints);
        self.debug.sync_watches(&self.watches);
        for line in self.debug.take_output() {
            self.build.push_line(line);
        }
        if !self.build.is_debug_running() {
            self.debug.finish();
        }
    }

    fn wait(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(90);
        while !done(self) {
            self.frame();
            if let DebugStatus::Failed(message) = self.debug.status() {
                panic!("debug session failed: {message}\n{}", self.build.output());
            }
            assert!(
                done(self) || (self.build.running() && Instant::now() < deadline),
                "{what} never happened; {:?}\n{}",
                self.debug.status(),
                self.build.output()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for_pause_at(&mut self, line: usize) {
        self.wait("the pause", |s| s.debug.is_paused());
        let (file, paused_line) = self.debug.paused_location().unwrap();
        assert_eq!(file.canonicalize().unwrap(), self.doc.path.canonicalize().unwrap());
        assert_eq!(paused_line, line);
    }

    fn wait_for_variable(&mut self, name: &str) {
        self.wait("the variables", |s| !s.debug.variables().is_empty());
        let shown = self.debug.variables().iter().any(|group| group.variables.iter().any(|v| v.name == name));
        assert!(shown, "{name} should be among the paused frame's variables");
    }

    /// The library source the program paused in, as fetched from the language
    /// server, from the paused line on and whole.
    fn library_source_paused_in(&mut self) -> (String, String) {
        self.wait("the pause", |s| s.debug.is_paused());
        let name = self.debug.call_stack()[0].name.clone();
        let location = self.debug.take_new_pause().unwrap_or_else(|| panic!("{name} has no source"));
        let uri = location.virtual_uri.expect("a library's source is a virtual document");
        let mut source = crate::goto_definition::GotoDefinitionState::default();
        source.open_virtual_document(&uri, location.line, &mut self.lsp);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.frame();
            if let Some(crate::goto_definition::Target::Ready { path, byte_offset }) = source.poll(&mut self.lsp, None) {
                assert_eq!(path, location.path);
                let text = std::fs::read_to_string(path).unwrap();
                return (text[byte_offset..].to_string(), text);
            }
            assert!(source.wants_repaint() && Instant::now() < deadline, "{uri} was not fetched");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn children_of(&mut self, variable: &VariableEntry) -> Vec<VariableEntry> {
        self.debug.load_children(variable.clone());
        self.wait("its contents", |s| s.debug.children(variable).is_some_and(|children| !children.is_loading()));
        let children = self.debug.children(variable).unwrap();
        assert_eq!(children.error, None);
        children.entries.clone()
    }

    /// `name: value` of the variable that the first `text` in the file ends in,
    /// as when the pointer rests on it; `None` when that shows none.
    fn point_at(&mut self, text: &str) -> Option<String> {
        let source = self.doc.buffer.to_string();
        let language = self.doc.language.unwrap();
        let mut parser = syntax::IncrementalParser::new(language).unwrap();
        parser.parse(&source);
        let line = source.lines().nth(self.debug.paused_location().unwrap().1).unwrap();
        let paused = line.as_ptr() as usize - source.as_ptr() as usize + line.len() - line.trim_start().len();
        let byte = source.find(text).unwrap() + text.len() - 1;
        let path = syntax::debug_variable_path(parser.tree().unwrap(), &source, language, byte, paused)?;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let mut wanted = Wanted::default();
            if let Found::Variable(variable) = self.debug.find_variable(&path, language, &mut wanted)? {
                return Some(format!("{}: {}", variable.name, variable.value));
            }
            assert!(Instant::now() < deadline, "{text} is never there");
            self.debug.load(wanted);
            self.frame();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// What `expression` comes to in the selected frame.
    fn evaluate(&mut self, expression: &str) -> crate::debug_state::Evaluated {
        self.debug.evaluate(expression.to_string());
        self.wait("its value", |s| s.debug.asked().is_some_and(|(_, value)| value.is_some()));
        self.debug.asked().unwrap().1.unwrap().clone()
    }

    fn completions(&mut self, typed: &str, rest: &str) -> Vec<crate::debug_state::CompletionTarget> {
        self.debug.complete(typed, rest);
        self.wait("the completions", |s| s.debug.completions().is_some_and(|completions| completions.typed == typed));
        self.debug.completions().unwrap().targets.clone()
    }

    fn watched(&mut self, expression: &str) -> crate::debug_state::Evaluated {
        self.wait("the watch's value", |s| s.debug.watched(expression).is_some());
        self.debug.watched(expression).unwrap().clone()
    }

    /// The loop's `i` once `LOOP` has paused in its body.
    fn turn_paused_in(&mut self) -> String {
        self.wait_for_pause_at(4);
        self.wait_for_variable("i");
        let mut shown = self.debug.variables().iter().flat_map(|group| &group.variables);
        shown.find(|v| v.name == "i").unwrap().value.clone()
    }

    /// Stops the program that was told to connect to `port`, and waits for its
    /// JVM to be gone.
    fn stop_leaving_nothing_behind(&mut self, port: u16) {
        let address = format!("address=127.0.0.1:{port}");
        let jvms = || {
            std::fs::read_dir("/proc")
                .unwrap()
                .flatten()
                .filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok())
                .filter(|line| String::from_utf8_lossy(line).split('\0').any(|arg| arg.starts_with("-agentlib") && arg.ends_with(&address)))
                .count()
        };
        assert_eq!(jvms(), 1);
        self.debug.stop();
        self.build.stop();
        let deadline = Instant::now() + Duration::from_secs(15);
        while jvms() > 0 {
            assert!(Instant::now() < deadline, "the program's JVM outlived Stop");
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn continue_to_the_end(&mut self) {
        self.debug.continue_();
        self.wait("the end of the session", |s| s.debug.status() == DebugStatus::Idle);
    }
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_of_a_program_against_a_real_server_compiles_it_and_shows_its_output() {
    let mut session = Session::open(
        "maven",
        &[("pom.xml", POM), ("src/main/java/com/example/Main.java", MAIN)],
        "src/main/java/com/example/Main.java",
        3,
    );
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    session.wait_for_pause_at(3);
    assert!(!session.build.output().contains("fixture running"), "paused before the line runs");
    assert_eq!(session.debug.status(), DebugStatus::Attached);
    // java-debug reports a frame's `name` with its class and full signature.
    assert_eq!(session.debug.call_stack()[0].name, "Main.main(String[])");
    session.wait_for_variable("args");

    session.debug.step_over();
    session.wait_for_pause_at(4);
    session.continue_to_the_end();
    let output = session.build.output();
    assert!(output.contains("fixture running") && output.contains("fixture done"), "{output}");
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_of_one_maven_test_against_a_real_server_pauses_in_it() {
    debug_one_test("maven", &[("pom.xml", POM)]);
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and gradle on PATH; run with --ignored"]
fn java_debug_of_one_gradle_test_against_a_real_server_pauses_in_it() {
    debug_one_test("gradle", &[("build.gradle", BUILD_GRADLE), SETTINGS_GRADLE]);
}

fn debug_one_test(tool: &str, build_files: &[(&str, &str)]) {
    let mut session = Session::open(
        tool,
        &[build_files, &[("src/test/java/com/example/CalcTest.java", CALC_TEST)]].concat(),
        "src/test/java/com/example/CalcTest.java",
        7,
    );
    let port = session.debug_port();
    session
        .build
        .start_config(session.dir.path(), &session.tool, fg_core::RunConfig::of_tests("", "com.example.CalcTest#adds"), Some(port))
        .unwrap();

    session.wait_for_pause_at(7);
    session.debug.step_over();
    session.wait_for_pause_at(8);
    session.wait_for_variable("sum");
    session.continue_to_the_end();
    let output = session.build.output();
    assert!(output.contains("Tests: 1 total, 1 passed"), "{output}");
}

/// A loop whose body is 0-indexed line 4.
const LOOP: &str = r#"package com.example;
public class Main {
    public static void main(String[] args) {
        for (int i = 0; i < 5; i++) {
            System.out.println("turn " + i);
        }
    }
}
"#;

/// Also that java-debug evaluates a condition although the attach arguments
/// name no project, and that a condition changed while paused counts.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_only_when_a_breakpoints_condition_holds() {
    let mut session = Session::open(
        "maven",
        &[("pom.xml", POM), ("src/main/java/com/example/Main.java", LOOP)],
        "src/main/java/com/example/Main.java",
        4,
    );
    let set = |session: &mut Session, condition: &str| {
        session.doc.breakpoints.insert(4, fg_core::Breakpoint::When(condition.to_string()));
    };
    set(&mut session, "i == 2");
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    assert_eq!(session.turn_paused_in(), "2");
    assert!(session.debug.take_notices().is_empty());

    // One that cannot be evaluated pauses at once and says why.
    set(&mut session, "nowhere > 1");
    session.frame();
    session.debug.continue_();
    assert_eq!(session.turn_paused_in(), "3");
    let notices = session.debug.take_notices();
    assert!(notices.iter().any(|notice| notice.contains("nowhere")), "{notices:?}");

    set(&mut session, "i > 100");
    session.frame();
    session.continue_to_the_end();
    assert!(session.build.output().contains("turn 4"), "{}", session.build.output());
}

/// Also that a count changed while paused counts, from there on.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_only_on_a_breakpoints_hit_count() {
    let mut session = Session::open(
        "maven",
        &[("pom.xml", POM), ("src/main/java/com/example/Main.java", LOOP)],
        "src/main/java/com/example/Main.java",
        4,
    );
    session.doc.breakpoints.insert(4, fg_core::Breakpoint::OnHit(2));
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();
    assert_eq!(session.turn_paused_in(), "1");

    session.doc.breakpoints.insert(4, fg_core::Breakpoint::OnHit(3));
    session.frame();
    session.debug.continue_();
    assert_eq!(session.turn_paused_in(), "4");
    session.continue_to_the_end();
}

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

/// The log point is in a file that has no tab.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_prints_a_closed_files_log_point_without_pausing() {
    const GREETER: &str = "package com.example;\npublic class Greeter {\n    static void greet(int i) {\n        System.out.println(\"hello\");\n    }\n}\n";
    let main = LOOP.replace("System.out.println(\"turn \" + i);", "Greeter.greet(i);");
    let mut session = Session::open(
        "maven",
        &[
            ("pom.xml", POM),
            ("src/main/java/com/example/Main.java", &main),
            ("src/main/java/com/example/Greeter.java", GREETER),
        ],
        "src/main/java/com/example/Main.java",
        4,
    );
    session.doc.breakpoints = [(4, fg_core::Breakpoint::OnHit(5))].into();
    let log = fg_core::Breakpoint::Log("say \"{i}\", 5% of {i + 10}".to_string());
    let greeter = session.dir.path().join("src/main/java/com/example/Greeter.java");
    session.closed = Some((greeter, [(3, log)].into()));
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    // The first pause there is: none of the log point's came before it.
    assert_eq!(session.turn_paused_in(), "4");
    session.continue_to_the_end();
    let output = session.build.output();
    for i in 0..5 {
        assert!(output.contains(&format!("say \"{i}\", 5% of {}\n", i + 10)), "{output}");
    }
    assert!(session.debug.take_notices().is_empty());
}

/// 0-indexed line 9 calls into the JDK and then into `GREETER_LIBRARY`. The
/// first `greet` has its class loaded by then: stepping into a call that loads
/// its class stops in the class loader.
const LIBRARY_TEST: &str = r#"package com.example;

import java.util.ArrayList;
import java.util.List;
import org.junit.jupiter.api.Test;

class LibraryTest {
    @Test void steps() {
        var numbers = new ArrayList<>(List.of(10, 20, org.library.Greeter.greet(1)));
        org.library.Greeter.greet(numbers.size());
    }
}
"#;

/// Compiled into a jar without its source.
const GREETER_LIBRARY: &str = "package org.library;\npublic class Greeter {\n    public static int greet(int times) {\n        int answer = times * 7;\n        return answer;\n    }\n}\n";

/// Puts `greeter.jar` in `dir`.
fn build_greeter_library(jdk: &std::path::Path, dir: &std::path::Path) {
    test_support::write_file(dir, "Greeter.java", GREETER_LIBRARY);
    let run = |program: &str, args: &[&str]| {
        let status = std::process::Command::new(jdk.join("bin").join(program)).args(args).current_dir(dir).status();
        assert!(status.is_ok_and(|status| status.success()), "{program} failed");
    };
    run("javac", &["--release", "17", "-g", "-d", "classes", "Greeter.java"]);
    run("jar", &["--create", "--file", "greeter.jar", "-C", "classes", "."]);
}

/// Whether the library has its source attached (the JDK) or is decompiled (the
/// jar). The paused line is right only in the first: java-debug would give the
/// decompiled text's own line (`debugSupportOnDecompiledSource`), but then each
/// pause waits up to 10 s per library on the stack for its source to download.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_shows_a_librarys_source_and_what_a_list_holds() {
    // The JDK whose source is shown has to be the one the test runs on.
    let jdk = std::env::var("FOXGARDEN_JDTLS_JAVA_HOME").expect("FOXGARDEN_JDTLS_JAVA_HOME names a JDK 21");
    let settings = serde_json::json!({ "settings": { "java.jdk": jdk } }).to_string();
    let library = test_support::tempdir();
    build_greeter_library(std::path::Path::new(&jdk), library.path());
    let dependency = format!(
        "<dependencies><dependency><groupId>org.library</groupId><artifactId>greeter</artifactId><version>1</version>\
         <scope>system</scope><systemPath>{}</systemPath></dependency>",
        library.path().join("greeter.jar").display()
    );
    let pom = POM.replace("<dependencies>", &dependency);
    let mut session = Session::open(
        "maven",
        &[
            ("pom.xml", &pom),
            (".foxgarden/project.json", &settings),
            ("src/test/java/com/example/LibraryTest.java", LIBRARY_TEST),
        ],
        "src/test/java/com/example/LibraryTest.java",
        9,
    );
    let port = session.debug_port();
    session.build.start_config(session.dir.path(), &session.tool, fg_core::RunConfig::of_tests("", "com.example.LibraryTest#steps"), Some(port)).unwrap();
    session.wait_for_pause_at(9);

    session.wait_for_variable("numbers");
    let mut shown = session.debug.variables().iter().flat_map(|group| &group.variables);
    let numbers = shown.find(|variable| variable.name == "numbers").unwrap().clone();
    assert_eq!(numbers.indexed, 3);
    let elements = session.children_of(&numbers);
    assert_eq!(elements.len(), 3);
    assert!(elements[1].lazy, "{elements:?}");
    let resolved = session.children_of(&elements[1]);
    assert!(resolved.len() == 1 && resolved[0].value.contains("20") && resolved[0].name == "1", "{resolved:?}");
    let fields = session.children_of(&resolved[0]);
    assert!(fields.iter().any(|field| field.name == "value" && field.value == "20"), "{fields:?}");

    session.debug.step_into();
    let (from_line, _) = session.library_source_paused_in();
    assert!(from_line.trim_start().starts_with("return size;"), "{from_line:.80}");
    session.debug.step_out();
    session.wait_for_pause_at(9);
    session.debug.step_into();
    let (_, decompiled) = session.library_source_paused_in();
    assert!(decompiled.contains("= times * 7;"), "{decompiled}");

    // The caller, a frame down, has its variables too.
    session.debug.select_frame(1);
    session.wait_for_variable("numbers");
    session.continue_to_the_end();
}

/// A test run that starts a JVM per class: each is attached to in its turn.
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_follows_every_program_a_test_run_starts() {
    let pom = POM.replace(
        "<maven.compiler.release>",
        "<reuseForks>false</reuseForks><maven.compiler.release>",
    );
    let other = CALC_TEST.replace("CalcTest", "CalcAgainTest");
    let mut session = Session::open(
        "maven",
        &[
            ("pom.xml", &pom),
            ("src/test/java/com/example/CalcTest.java", CALC_TEST),
            ("src/test/java/com/example/CalcAgainTest.java", &other),
        ],
        "src/test/java/com/example/CalcTest.java",
        7,
    );
    let port = session.debug_port();
    session
        .build
        .start_config(session.dir.path(), &session.tool, fg_core::RunConfig::of_tests("", "com.example.Calc*Test"), Some(port))
        .unwrap();

    session.wait_for_pause_at(7);
    session.continue_to_the_end();
    let output = session.build.output();
    assert!(output.contains("Tests run: 4, Failures: 0"), "{output}");
}

/// Stop while paused leaves neither the build nor the test's JVM behind.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and gradle on PATH; run with --ignored"]
fn java_debug_stopped_while_paused_leaves_no_test_process_behind() {
    let mut session = Session::open(
        "gradle",
        &[("build.gradle", BUILD_GRADLE), SETTINGS_GRADLE, ("src/test/java/com/example/CalcTest.java", CALC_TEST)],
        "src/test/java/com/example/CalcTest.java",
        7,
    );
    let port = session.debug_port();
    session
        .build
        .start_config(session.dir.path(), &session.tool, fg_core::RunConfig::of_tests("", "com.example.CalcTest#adds"), Some(port))
        .unwrap();
    session.wait_for_pause_at(7);
    session.stop_leaving_nothing_behind(port);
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

const KOTLIN_POM: &str = r#"<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>com.example</groupId>
  <artifactId>not-the-folder-name</artifactId>
  <version>1.0.0</version>
  <properties>
    <maven.compiler.release>17</maven.compiler.release>
    <kotlin.version>2.0.21</kotlin.version>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
  </properties>
  <dependencies>
    <dependency>
      <groupId>org.jetbrains.kotlin</groupId>
      <artifactId>kotlin-stdlib</artifactId>
      <version>${kotlin.version}</version>
    </dependency>
  </dependencies>
  <build>
    <plugins>
      <plugin>
        <groupId>org.jetbrains.kotlin</groupId>
        <artifactId>kotlin-maven-plugin</artifactId>
        <version>${kotlin.version}</version>
        <executions>
          <execution>
            <id>compile</id>
            <phase>process-sources</phase>
            <goals><goal>compile</goal></goals>
            <configuration>
              <jvmTarget>17</jvmTarget>
              <sourceDirs>
                <sourceDir>src/main/kotlin</sourceDir>
                <sourceDir>src/main/java</sourceDir>
              </sourceDirs>
            </configuration>
          </execution>
        </executions>
      </plugin>
    </plugins>
  </build>
</project>
"#;

const KOTLIN_MAIN: &str = r#"package com.example

data class Order(val id: Int, val name: String)

class Shop(private val orders: List<Order>) {
    fun total(limit: Int): Int {
        var sum = 0
        val big = orders.filter {
            it.id > limit
        }
        for (order in big) {
            sum += order.id
        }
        return sum
    }
}

fun Shop.twice(limit: Int): Int {
    val total = total(limit)
    return Helper.twice(total)
}

fun main() {
    val shop = Shop(listOf(Order(1, "a"), Order(2, "b"), Order(3, "c")))
    println("twice ${shop.twice(1)}")
    val later = object : Runnable {
        override fun run() {
            println("later")
        }
    }
    later.run()
}
"#;

const JAVA_HELPER: &str = "package com.example;
public class Helper {
    public static int twice(int n) {
        return n * 2;
    }
}
";

impl Session {
    /// The program of `KOTLIN_MAIN`, about to be debugged. The file is not where
    /// its package says, which Kotlin allows.
    fn of_kotlin(breakpoint: usize) -> Self {
        let main = "src/main/kotlin/Main.kt";
        let helper = "src/main/java/com/example/Helper.java";
        Self::open("maven", &[("pom.xml", KOTLIN_POM), (main, KOTLIN_MAIN), (helper, JAVA_HELPER)], main, breakpoint)
    }

    fn debug_kotlin(&mut self) {
        let port = self.debug_port();
        let config = fg_core::RunConfig { main_class: "com.example.MainKt".to_string(), ..Default::default() };
        self.build.start_config(self.dir.path(), &self.tool, config, Some(port)).unwrap();
    }

    fn names_shown(&mut self) -> Vec<String> {
        self.wait("the variables", |s| !s.debug.variables_loading());
        self.debug.variables().iter().flat_map(|group| &group.variables).map(|variable| variable.name.clone()).collect()
    }
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_debugs_kotlin_and_the_java_it_calls() {
    // In the loop. No tab is a Java file, so the server is started for this.
    let mut session = Session::of_kotlin(11);
    let helper = session.dir.path().join("src/main/java/com/example/Helper.java");
    session.closed = Some((helper.clone(), [(3, fg_core::Breakpoint::default())].into()));
    session.debug_kotlin();

    session.wait_for_pause_at(11);
    assert_eq!(session.names_shown(), ["order", "sum", "big", "limit", "this"].map(str::to_string), "none of the compiler's own");
    for (expression, expected) in [("order.id", "2"), ("order?.name", "\"b\""), ("sum", "0"), ("orders", "Arrays$ArrayList"), ("this.orders", "Arrays$")] {
        let value = session.evaluate(expression).unwrap();
        assert!(value.name == expression && value.value.starts_with(expected), "{value:?}");
    }
    assert!(session.evaluate("order").unwrap().value.contains("Order(id=2, name=b)"));
    // What the pointer asks for.
    for (text, expected) in [("            sum", "sum: 0"), ("sum += order", "order: Order"), ("it.id > limit", "limit: 1")] {
        let shown = session.point_at(text).unwrap();
        assert!(shown.starts_with(expected), "{shown}");
    }
    assert_eq!(session.evaluate("order.nothing").unwrap_err(), fg_i18n::t().debug.only_variables);
    session.watches.push("order.id".to_string());
    assert_eq!(session.watched("order.id").unwrap().value, "2");
    let frame = &session.debug.call_stack()[1];
    assert_eq!((frame.name.as_str(), frame.location.as_ref().unwrap().line), ("MainKt.twice(Shop,int)", 18));
    session.debug.step_over();
    session.wait_for_pause_at(10);
    session.debug.continue_();
    session.wait_for_pause_at(11);
    session.debug.step_out();
    session.wait_for_pause_at(18);
    assert_eq!(session.names_shown(), ["->total()", "this@twice", "limit"].map(str::to_string), "what it returned first");
    session.debug.continue_();

    session.wait("the pause in Java", |s| s.debug.is_paused());
    assert_eq!(session.debug.paused_location().unwrap(), (helper.as_path(), 3));
    assert_eq!(session.debug.call_stack()[1].location.as_ref().unwrap().line, 19);
    session.continue_to_the_end();
    assert!(session.build.output().contains("twice 10"), "{}", session.build.output());
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_steps_through_kotlins_inlined_functions_by_the_files_lines() {
    let mut session = Session::of_kotlin(7);
    session.doc.breakpoints.insert(27, fg_core::Breakpoint::default());
    session.debug_kotlin();

    session.wait_for_pause_at(7);
    // Into `filter`'s lambda, once for each order, and out of it.
    for line in [8, 8, 8, 7] {
        session.debug.step_over();
        session.wait_for_pause_at(line);
    }
    session.debug.continue_();
    // In a class without a name, whose file only its own name tells.
    session.wait_for_pause_at(27);
    session.continue_to_the_end();
}

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_steps_into_a_kotlin_function() {
    let mut session = Session::of_kotlin(24);
    session.debug_kotlin();

    session.wait_for_pause_at(24);
    session.debug.step_into();
    session.wait_for_pause_at(18);
    session.debug.step_into();
    session.wait_for_pause_at(6);
    session.continue_to_the_end();
}

/// It pauses at the 0-indexed lines 9, in an object made in a function, and 16,
/// in an inner class.
const KOTLIN_AROUND: &str = r#"package com.example

class Shop(val name: String) {
    private val orders = listOf(4, 5, 6)

    fun sell(limit: Int, sizes: Array<String>) {
        val half = limit / 2
        val later = object : Runnable {
            override fun run() {
                println("$half $limit $name ${sizes.size} ${orders.size}")
            }
        }
        later.run()
    }

    inner class Desk(val left: Int) {
        fun open() = println("$left ${this@Shop.name}")
    }
}

fun main() {
    val shop = Shop("tea")
    shop.sell(6, arrayOf("a", "b"))
    shop.Desk(3).open()
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_finds_kotlins_captured_and_outer_variables() {
    let main = "src/main/kotlin/Main.kt";
    let mut session = Session::open("maven", &[("pom.xml", KOTLIN_POM), (main, KOTLIN_AROUND)], main, 9);
    session.doc.breakpoints.insert(16, fg_core::Breakpoint::default());
    session.debug_kotlin();
    session.wait_for_pause_at(9);
    session.wait_for_variable("this");
    for (text, expected) in [
        ("println(\"$half", "half: 3"),
        ("$half $limit", "limit: 6"),
        ("$limit $name", "name: \"tea\""),
        ("${sizes.size", "size: 2"),
        ("${orders.size", "size: 3"),
    ] {
        assert_eq!(session.point_at(text).as_deref(), Some(expected), "{text}");
    }
    session.debug.continue_();
    session.wait_for_pause_at(16);
    session.wait_for_variable("this");
    assert_eq!(session.point_at("$left").as_deref(), Some("left: 3"));
    assert_eq!(session.point_at("this@Shop.name").as_deref(), Some("name: \"tea\""));
    session.continue_to_the_end();
}

/// Throws one that it catches (line 6), one that is the JDK's own affair
/// (line 11), and one that nothing catches (line 14), in a thread's end.
const THROWS: &str = r#"package com.example;

public class Main {
    static int number(String text) {
        try {
            return Integer.parseInt(text);
        } catch (NumberFormatException e) {
            return 0;
        }
    }
    public static void main(String[] args) throws Exception {
        try { Class.forName("nowhere.Nothing"); } catch (ClassNotFoundException e) { System.out.println("no class"); }
        System.out.println("number " + number("x"));
        System.out.println("number " + number("y"));
        java.util.Optional.empty().orElseThrow(() -> new IllegalStateException("nothing \"there\""));
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_on_the_exceptions_chosen() {
    let main = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (main, THROWS)], main, 0);
    session.doc.breakpoints.clear();
    session.exceptions = vec!["caught", "uncaught"];
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    // Thrown in the JDK, shown where the project called it.
    session.wait_for_pause_at(5);
    session.wait_for_variable("text");
    assert_eq!(session.debug.exception(), Some("java.lang.NumberFormatException: For input string: \"x\""));
    assert!(session.debug.selected_frame() > 0 && session.debug.call_stack()[0].name.contains("Integer.parseInt"), "{}", session.debug.call_stack()[0].name);
    assert_eq!(session.evaluate("text.length()").unwrap().value, "1");
    assert!(session.build.output().contains("no class"), "passed over");

    session.exceptions = vec!["uncaught"];
    session.frame();
    session.wait("the server's answer", |s| s.debug.knows_what_to_pause_on());
    session.debug.continue_();
    session.wait_for_pause_at(14);
    assert_eq!(session.debug.exception().map(|told| told.is_empty()), Some(true), "still to be told");
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| !told.is_empty()));
    assert_eq!(session.debug.exception(), Some("java.lang.IllegalStateException: nothing \"there\""));
    session.continue_to_the_end();
    assert_eq!(session.build.output().matches("number 0").count(), 2, "{}", session.build.output());
}

/// Throws a JDK one in the JDK, two of its own, one of them only through the
/// class it extends, and catches all.
const THROWS_ITS_OWN: &str = r#"package com.example;

public class Main {
    static class Lost extends RuntimeException { }
    static class LostLine extends Lost { }
    static void run(Runnable step) {
        try { step.run(); } catch (RuntimeException e) { System.out.println("caught " + e.getClass().getSimpleName()); }
    }
    static void read() {
        try {
            new java.io.FileInputStream("/nowhere/at-all");
        } catch (java.io.IOException e) { System.out.println("no file"); }
    }
    public static void main(String[] args) {
        run(() -> Integer.parseInt("x"));
        run(() -> { throw new LostLine(); });
        read();
        run(() -> Integer.parseInt("y"));
        run(() -> { throw new IllegalStateException(); });
    }
}
"#;

#[test]
#[ignore = "needs a real jdtls install, a JDK 21, and mvn on PATH; run with --ignored"]
fn java_debug_against_a_real_server_pauses_on_the_classes_of_exceptions_chosen() {
    let main = "src/main/java/com/example/Main.java";
    let mut session = Session::open("maven", &[("pom.xml", POM), (main, THROWS_ITS_OWN)], main, 0);
    session.doc.breakpoints.clear();
    session.exceptions = vec!["caught", "uncaught"];
    session.exception_classes = vec!["com.example.Main.Lost", "java.io.FileNotFoundException"];
    let port = session.debug_port();
    let config = fg_core::RunConfig { main_class: "com.example.Main".to_string(), ..Default::default() };
    session.build.start_config(session.dir.path(), &session.tool, config, Some(port)).unwrap();

    // One that extends a class chosen, which was not loaded when it was.
    session.wait_for_pause_at(15);
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| told.contains("LostLine")));
    assert!(session.build.output().contains("caught NumberFormatException"), "passed over");

    // Thrown by the JDK in one of its own classes.
    session.debug.continue_();
    session.wait_for_pause_at(10);
    session.wait("what it is", |s| s.debug.exception().is_some_and(|told| told.contains("FileNotFoundException")));

    session.exception_classes = vec!["java.lang.IllegalStateException"];
    session.frame();
    session.wait("the server's answer", |s| s.debug.knows_what_to_pause_on());
    session.debug.continue_();
    session.wait_for_pause_at(18);
    session.continue_to_the_end();
    assert_eq!(session.build.output().matches("caught NumberFormatException").count(), 2, "{}", session.build.output());
}
