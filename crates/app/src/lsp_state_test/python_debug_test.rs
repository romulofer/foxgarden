//! Debugging Python programs end to end with a real debugpy, which needs no
//! language server.
//!
//! `#[ignore]`d: point `FOXGARDEN_PYTHON_VENV` at a virtual environment with
//! `debugpy` and `pytest` in it, and run with `--ignored python_debug`.

use super::*;
use crate::debug_state::{DebugState, DebugStatus, Found, ToDebug, VariableEntry, Wanted};
use crate::panels::build_panel::BuildState;

use std::time::{Duration, Instant};

use fg_core::Document;

/// The body of `add` is on 0-indexed lines 13 to 15.
const APP: &str = r#"import sys


class Order:
    def __init__(self, id, items):
        self.id = id
        self.items = items
        self.customer = {"name": "Ann"}


def add(order, extra):
    """Adds."""

    total = sum(order.items) + extra
    print("total", total)
    return total


if __name__ == "__main__":
    print("args", sys.argv[1:])
    order = Order(7, [1, 2, 3])
    for turn in range(3):
        add(order, turn)
    print("done")
"#;

/// The breakpoint goes on `total`, 0-indexed line 5.
const TEST: &str = r#"from app import Order, add


def test_adds():
    order = Order(1, [1, 2])
    total = add(order, 1)
    assert total == 4


def test_fails():
    assert add(Order(1, []), 1) == 2
"#;

const THROWS: &str = r#"import json


def number(text):
    try:
        return int(text)
    except ValueError:
        return json.loads(text)


number("{}")
number("no")
"#;

/// Throws, on 0-indexed line 10, one of each class told of, and catches it.
const THROWS_EACH: &str = r#"from shop import orders


class Own(Exception):
    pass


def throws(thrown):
    print("throws", type(thrown).__name__)
    try:
        raise thrown
    except Exception:
        pass


for thrown in [ValueError(1), KeyError(2), orders.Missing(3), orders.Late(4), Own(5)]:
    throws(thrown)
"#;

struct Session {
    dir: tempfile::TempDir,
    doc: Document,
    lsp: LspState,
    debug: DebugState,
    build: BuildState,
    watches: Vec<String>,
    /// The exceptions to pause on.
    exceptions: Vec<&'static str>,
    exception_classes: Vec<&'static str>,
}

impl Session {
    fn open(open: &str, breakpoints: &[(usize, fg_core::Breakpoint)]) -> Self {
        test_support::install_grammars();
        let dir = test_support::tempdir();
        for (name, content) in [("app.py", APP), ("throws.py", THROWS), ("throws_each.py", THROWS_EACH), ("test_app.py", TEST), ("pyproject.toml", "")] {
            std::fs::write(dir.path().join(name), content).unwrap();
        }
        let environment = std::env::var("FOXGARDEN_PYTHON_VENV").expect("FOXGARDEN_PYTHON_VENV");
        std::os::unix::fs::symlink(environment, dir.path().join(".venv")).unwrap();
        let mut doc = Document::open(dir.path().join(open), test_support::languages()).unwrap();
        doc.breakpoints.extend(breakpoints.iter().cloned());
        Self { dir, doc, lsp: LspState::default(), debug: DebugState::default(), build: BuildState::default(), watches: Vec::new(), exceptions: Vec::new(), exception_classes: Vec::new() }
    }

    fn debug(&mut self, config: fg_core::RunConfig) {
        let languages = test_support::languages();
        let tool = languages.detect_build_tool(self.dir.path()).unwrap();
        let port = self.debug.start(&mut self.lsp, languages, ToDebug { tool: &tool, root: self.dir.path(), files: Vec::new(), file: None, launcher: None, wake: noop_waker() }).unwrap();
        self.build.start_config(self.dir.path(), &tool, config, Some(port)).unwrap();
    }

    fn debug_app(&mut self) {
        let app = self.doc.path.display().to_string();
        self.debug(fg_core::RunConfig { main_class: app, program_args: "one 'two three'".to_string(), ..Default::default() });
    }

    /// What `app.rs` does every frame.
    fn frame(&mut self) {
        self.build.poll();
        self.debug.reach_server(&mut self.lsp);
        let filters = self.exceptions.iter().map(|filter| filter.to_string()).collect();
        let chosen = fg_extension::ExceptionChoice { filters, classes: self.exception_classes.iter().map(|class| class.to_string()).collect() };
        self.debug.pause_on(&mut self.lsp, test_support::languages(), chosen);
        let breakpoints = [(self.doc.path.as_path(), &self.doc.breakpoints)].into_iter();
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
        let deadline = Instant::now() + Duration::from_secs(30);
        while !done(self) {
            self.frame();
            if let DebugStatus::Failed(message) = self.debug.status() {
                panic!("debug session failed: {message}\n{}", self.build.output());
            }
            assert!(Instant::now() < deadline, "{what} never happened; {:?}\n{}", self.debug.status(), self.build.output());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_for_pause_at(&mut self, line: usize) {
        self.wait("the pause", |s| s.debug.is_paused());
        let (file, paused_line) = self.debug.paused_location().unwrap();
        assert_eq!((file, paused_line), (self.doc.path.as_path(), line));
        self.wait("the variables", |s| !s.debug.variables().is_empty());
    }

    fn evaluate(&mut self, expression: &str) -> Result<String, String> {
        self.debug.evaluate(expression.to_string());
        self.wait("its value", |s| s.debug.asked().is_some_and(|(_, value)| value.is_some()));
        self.debug.asked().unwrap().1.unwrap().clone().map(|variable| variable.value)
    }

    /// `name: value` of the variable the first `text` in the file ends in.
    fn point_at(&mut self, text: &str) -> Option<String> {
        let source = self.doc.buffer.to_string();
        let language = self.doc.language.unwrap();
        let mut parser = syntax::IncrementalParser::new(language).unwrap();
        parser.parse(&source);
        let line = source.lines().nth(self.debug.paused_location().unwrap().1).unwrap();
        let paused = line.as_ptr() as usize - source.as_ptr() as usize + line.len() - line.trim_start().len();
        let byte = source.find(text).unwrap() + text.len() - 1;
        let path = syntax::debug_variable_path(parser.tree().unwrap(), &source, language, byte, paused)?;
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut wanted = Wanted::default();
            if let Found::Variable(VariableEntry { name, value, .. }) = self.debug.find_variable(&path, language, &mut wanted)? {
                return Some(format!("{name}: {value}"));
            }
            assert!(Instant::now() < deadline, "{text} is never there");
            self.debug.load(wanted);
            self.frame();
        }
    }

    fn continue_to_the_end(&mut self) -> String {
        self.debug.continue_();
        self.wait("the end of the session", |s| s.debug.status() == DebugStatus::Idle && !s.build.running());
        self.build.output().to_string()
    }
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_of_a_file_pauses_shows_its_variables_and_steps() {
    let mut session = Session::open("app.py", &[(13, fg_core::Breakpoint::default())]);
    session.debug_app();
    session.wait_for_pause_at(13);
    let frames: Vec<&str> = session.debug.call_stack().iter().map(|frame| frame.name.as_str()).collect();
    assert_eq!(frames, ["add", "<module>"]);
    assert_eq!(session.debug.call_stack()[0].source_name, "app.py");
    let locals = &session.debug.variables()[0];
    assert_eq!(locals.variables.iter().map(|variable| variable.name.as_str()).collect::<Vec<_>>(), ["extra", "order"]);

    assert_eq!(session.point_at("sum(order.items").as_deref(), Some("items: [1, 2, 3]"));
    assert_eq!(session.point_at("+ extra").as_deref(), Some("extra: 0"));
    assert_eq!(session.point_at("def __init__(self"), None, "another function's");
    assert_eq!(session.evaluate("order.customer['name'] + '!'"), Ok("'Ann!'".to_string()));
    // Python 3.13 adds what may have been meant.
    let unknown = session.evaluate("nope").unwrap_err();
    assert!(unknown.starts_with("NameError: name 'nope' is not defined"), "{unknown}");
    assert_eq!(session.evaluate("extra = 10"), Ok(String::new()));

    session.debug.complete("order.it", "");
    session.wait("the completions", |s| s.debug.completions().is_some());
    let offered: Vec<&str> = session.debug.completions().unwrap().targets.iter().map(|target| target.text.as_str()).collect();
    assert_eq!(offered, ["items"]);

    session.debug.step_over();
    session.wait_for_pause_at(14);
    assert_eq!(session.evaluate("total"), Ok("16".to_string()));
    session.doc.breakpoints.clear();
    session.frame();
    let output = session.continue_to_the_end();
    assert!(output.contains("args ['one', 'two three']") && output.contains("total 16\ntotal 7\ntotal 8\ndone"), "{output}");
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_follows_conditions_counts_and_log_points() {
    use fg_core::Breakpoint;
    let mut session = Session::open(
        "app.py",
        &[(13, Breakpoint::When("extra == 1".to_string())), (14, Breakpoint::Log("it's {order.id} \"{total}\"".to_string())), (15, Breakpoint::OnHit(3))],
    );
    session.watches.push("extra".to_string());
    session.debug_app();
    session.wait_for_pause_at(13);
    session.wait("the watch", |s| s.debug.watched("extra").is_some());
    assert_eq!(session.debug.watched("extra").unwrap().as_ref().unwrap().value, "1");
    session.debug.continue_();
    session.wait_for_pause_at(15);
    assert_eq!(session.evaluate("extra"), Ok("2".to_string()));
    let output = session.continue_to_the_end();
    for logged in ["it's 7 \"6\"", "it's 7 \"7\"", "it's 7 \"8\""] {
        assert_eq!(output.matches(logged).count(), 1, "{output}");
    }
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_of_tests_pauses_in_one_and_summarizes_them() {
    for (filter, summary) in [("test_app.py::test_adds", "Tests: 1 total, 1 passed"), ("", "Tests: 2 total, 1 passed, 1 failed")] {
        let mut session = Session::open("test_app.py", &[(5, fg_core::Breakpoint::default())]);
        session.debug(fg_core::RunConfig::of_tests("", filter));
        session.wait_for_pause_at(5);
        session.debug.step_into();
        session.wait("the pause in the function", |s| s.debug.call_stack().first().is_some_and(|frame| frame.name == "add"));
        let output = session.continue_to_the_end();
        assert!(output.contains(summary), "{output}");
    }
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_stopped_while_paused_leaves_no_process_behind() {
    let mut session = Session::open("app.py", &[(13, fg_core::Breakpoint::default())]);
    session.debug_app();
    session.wait_for_pause_at(13);
    // The program names the project's folder, the adapter runs in it.
    let folder = session.dir.path().to_path_buf();
    let left = || {
        let processes = std::fs::read_dir("/proc").unwrap().flatten();
        processes.filter(|process| std::fs::read_link(process.path().join("cwd")).is_ok_and(|cwd| cwd == folder)).count()
    };
    assert_eq!(left(), 2);
    session.debug.stop();
    session.build.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while left() > 0 {
        assert!(Instant::now() < deadline, "something outlived Stop");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_pauses_on_the_exceptions_chosen() {
    let what = |session: &Session| session.debug.exception().map(str::to_string);
    let mut session = Session::open("throws.py", &[]);
    session.exceptions = vec!["uncaught"];
    session.debug_app();
    session.wait_for_pause_at(7);
    let told = what(&session).unwrap();
    assert!(told.contains("JSONDecodeError") && told.contains("Expecting value"), "{told}");
    assert_eq!(session.evaluate("text"), Ok("'no'".to_string()));
    let output = session.continue_to_the_end();
    assert!(output.contains("Traceback"), "{output}");

    let mut session = Session::open("throws.py", &[]);
    session.exceptions = vec!["raised"];
    session.debug_app();
    session.wait_for_pause_at(5);
    assert!(what(&session).unwrap().contains("ValueError: invalid literal"), "{:?}", what(&session));
    session.exceptions.clear();
    session.frame();
    session.continue_to_the_end();

    // pytest catches what a test throws.
    let mut session = Session::open("test_app.py", &[]);
    session.exceptions = vec!["userUnhandled"];
    session.debug(fg_core::RunConfig::of_tests("", ""));
    session.wait_for_pause_at(10);
    assert!(what(&session).unwrap().contains("AssertionError"), "{:?}", what(&session));
    let output = session.continue_to_the_end();
    assert!(output.contains("Tests: 2 total, 1 passed, 1 failed"), "{output}");
}

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_pauses_on_the_classes_of_exceptions_chosen() {
    let mut session = Session::open("throws_each.py", &[]);
    let shop = session.dir.path().join("shop");
    std::fs::create_dir(&shop).unwrap();
    std::fs::write(shop.join("orders.py"), "print('orders is read')\n\n\nclass Missing(Exception): ...\n\n\nclass Late(Missing): ...\n").unwrap();
    let what = |session: &Session| session.debug.exception().unwrap().to_string();
    session.exceptions = vec!["raised"];
    session.exception_classes = vec!["shop.orders.Missing", "KeyError"];
    session.debug_app();
    session.wait_for_pause_at(10);
    assert!(what(&session).contains("KeyError"), "{}", what(&session));
    session.debug.continue_();
    session.wait_for_pause_at(10);
    assert!(what(&session).contains("Missing"), "{}", what(&session));
    // Chosen while it runs: the class of the file itself, no longer the others.
    session.exception_classes = vec!["throws_each.Own"];
    session.frame();
    session.debug.continue_();
    session.wait_for_pause_at(10);
    assert!(what(&session).contains("Own"), "{}", what(&session));
    let output = session.continue_to_the_end();
    assert_eq!(output.matches("orders is read").count(), 1, "{output}");

    // Thrown by a library, seen where the project's code called it, and not caught.
    let mut session = Session::open("throws.py", &[]);
    session.exceptions = vec!["uncaught"];
    session.exception_classes = vec!["json.JSONDecodeError"];
    session.debug_app();
    session.wait_for_pause_at(7);
    session.continue_to_the_end();
    let mut session = Session::open("throws.py", &[]);
    session.exceptions = vec!["uncaught"];
    session.exception_classes = vec!["KeyError"];
    session.debug_app();
    session.wait("the end", |s| !s.build.running());
    assert!(session.build.output().contains("Traceback"));

    // Thrown by a library, and caught or not.
    let mut session = Session::open("throws.py", &[]);
    session.exceptions = vec!["raised"];
    session.exception_classes = vec!["json.JSONDecodeError"];
    session.debug_app();
    session.wait_for_pause_at(7);
    // It pauses again in what called that function.
    session.exceptions.clear();
    session.frame();
    session.continue_to_the_end();
}

/// The function runs in a process of a pool, on 0-indexed line 5, started by a
/// program that a third one starts.
const POOL: &str = r#"import multiprocessing
import subprocess
import sys

def double(number):
    result = number * 2
    return result

if __name__ == "__main__":
    if sys.argv[1:] != ["inner"]:
        subprocess.run([sys.executable, __file__, "inner"], check=True)
        print("outer done")
    else:
        with multiprocessing.get_context("spawn").Pool(2) as pool:
            print("sum", sum(pool.map(double, [1, 2, 3], chunksize=1)))
"#;

#[test]
#[ignore = "needs debugpy; set FOXGARDEN_PYTHON_VENV and run with --ignored"]
fn python_debug_pauses_in_the_programs_that_the_debugged_one_starts() {
    let mut session = Session::open("app.py", &[]);
    let pool = session.dir.path().join("pool.py");
    std::fs::write(&pool, POOL).unwrap();
    session.doc = Document::open(pool, test_support::languages()).unwrap();
    session.doc.breakpoints.insert(5, fg_core::Breakpoint::default());
    let file = session.doc.path.display().to_string();
    session.debug(fg_core::RunConfig { main_class: file, ..Default::default() });

    let mut numbers = Vec::new();
    for _ in 0..3 {
        session.wait_for_pause_at(5);
        assert!(session.debug.child_program().is_some());
        numbers.push(session.evaluate("number").unwrap());
        session.debug.step_over();
        session.wait("the step", |s| s.debug.paused_location().is_some_and(|(_, line)| line == 6));
        session.debug.continue_();
    }
    numbers.sort();
    assert_eq!(numbers, ["1", "2", "3"]);
    session.wait("the end of the session", |s| s.debug.status() == DebugStatus::Idle && !s.build.running());
    let output = session.build.output().to_string();
    assert!(output.contains("sum 12") && output.contains("outer done"), "{output}");
}
