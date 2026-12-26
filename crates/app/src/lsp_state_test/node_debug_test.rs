//! Debugging Node.js for real: `FOXGARDEN_JS_DEBUG` is the folder of an unpacked
//! `js-debug-dap`, and `node` 22 or newer (it runs TypeScript itself) is on `PATH`.

use super::*;
use crate::debug_state::{DebugState, DebugStatus, Found, ToDebug, VariableEntry, Wanted};
use crate::panels::build_panel::BuildState;

use std::time::{Duration, Instant};

use fg_core::Document;

const APP: &str = r#"import { fork } from 'node:child_process';

interface Order { id: string; items: number[] }

function total(order: Order): number {
    let sum = 0;
    for (const item of order.items) {
        sum += item;
    }
    return sum;
}

const order: Order = { id: 'one', items: [1, 2, 3] };
console.log(`total: ${total(order)}`);
if (process.argv[2] === 'fork') {
    fork(new URL('./child.js', import.meta.url));
}
try {
    throw new RangeError('caught');
} catch {
    console.log('went on');
}
"#;
const CHILD: &str = "const answer = 42;\nconsole.log(`child: ${answer}`);\n";
const TEST: &str = "const { test } = require('node:test');\ntest('adds', () => {\n    const sum = 1 + 1;\n    require('node:assert').strictEqual(sum, 2);\n});\n";
const PACKAGE: &str = r#"{ "type": "module", "scripts": { "dev": "node app.ts" } }"#;

struct Session {
    dir: tempfile::TempDir,
    doc: Document,
    lsp: LspState,
    debug: DebugState,
    build: BuildState,
    watches: Vec<String>,
    /// The exceptions to pause on.
    exceptions: Vec<&'static str>,
}

impl Session {
    fn open(open: &str, breakpoints: &[(usize, fg_core::Breakpoint)]) -> Self {
        test_support::install_grammars();
        let dir = test_support::tempdir();
        for (name, content) in [("app.ts", APP), ("child.js", CHILD), ("app.test.cjs", TEST), ("package.json", PACKAGE)] {
            std::fs::write(dir.path().join(name), content).unwrap();
        }
        let mut doc = Document::open(dir.path().join(open), test_support::languages()).unwrap();
        doc.breakpoints.extend(breakpoints.iter().cloned());
        Self { dir, doc, lsp: LspState::default(), debug: DebugState::default(), build: BuildState::default(), watches: Vec::new(), exceptions: Vec::new() }
    }

    fn debug(&mut self, config: fg_core::RunConfig) {
        let languages = test_support::languages();
        let tool = languages.detect_build_tool(self.dir.path()).unwrap();
        let folder = std::env::var("FOXGARDEN_JS_DEBUG").expect("FOXGARDEN_JS_DEBUG");
        let launcher = std::path::Path::new(&folder).join("src/dapDebugServer.js");
        let port = self.debug.start(&mut self.lsp, languages, ToDebug { tool: &tool, root: self.dir.path(), files: Vec::new(), file: None, launcher: Some(launcher), wake: noop_waker() }).unwrap();
        self.build.start_config(self.dir.path(), &tool, config, Some(port)).unwrap();
    }

    fn debug_app(&mut self, arguments: &str) {
        let app = self.dir.path().join("app.ts").display().to_string();
        self.debug(fg_core::RunConfig { main_class: app, program_args: arguments.to_string(), ..Default::default() });
    }

    /// What `app.rs` does every frame.
    fn frame(&mut self) {
        self.build.poll();
        self.debug.reach_server(&mut self.lsp);
        let filters = self.exceptions.iter().map(|filter| filter.to_string()).collect();
        let chosen = fg_extension::ExceptionChoice { filters, classes: Vec::new() };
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

fn plain() -> fg_core::Breakpoint {
    fg_core::Breakpoint::default()
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_pauses_in_a_typescript_file_and_steps() {
    let mut session = Session::open("app.ts", &[(7, plain())]);
    session.watches = vec!["order.items.length".to_string()];
    session.debug_app("");
    session.wait_for_pause_at(7);
    // Not together with the step, which the adapter would then lose.
    session.doc.breakpoints.clear();
    assert_eq!(session.debug.call_stack()[0].name, "total");
    assert_eq!(session.point_at("let sum").as_deref(), Some("sum: 0"));
    assert_eq!(session.point_at("(const item").as_deref(), Some("item: 1"));
    assert_eq!(session.point_at("total(order").as_deref().map(|value| value.starts_with("order: ")), Some(true));
    assert_eq!(session.evaluate("sum + order.items[2]"), Ok("3".to_string()));
    assert!(session.evaluate("nothing.at.all").is_err());
    session.wait("the watch", |s| s.debug.watched("order.items.length").is_some());

    session.debug.step_out();
    session.wait("the step", |s| s.debug.is_paused() && s.debug.call_stack().first().is_some_and(|frame| frame.name != "total"));
    let output = session.continue_to_the_end();
    assert!(output.contains("total: 6") && output.contains("went on"), "{output}");
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_takes_conditions_and_log_points() {
    let logs = fg_core::Breakpoint::Log("sum is {sum}".to_string());
    let mut session = Session::open("app.ts", &[(7, fg_core::Breakpoint::When("item === 3".to_string())), (9, logs)]);
    session.debug_app("");
    session.wait_for_pause_at(7);
    assert_eq!(session.point_at("let sum").as_deref(), Some("sum: 3"));
    let output = session.continue_to_the_end();
    assert!(output.contains("sum is 6"), "{output}");

    let mut session = Session::open("app.ts", &[(7, fg_core::Breakpoint::OnHit(2))]);
    session.debug_app("");
    session.wait_for_pause_at(7);
    assert_eq!(session.point_at("let sum").as_deref(), Some("sum: 1"));
    session.continue_to_the_end();
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_pauses_on_exceptions_only_where_chosen() {
    let mut session = Session::open("app.ts", &[]);
    session.exceptions = vec!["uncaught"];
    session.debug_app("");
    session.wait("the end", |s| !s.build.running());
    assert!(session.build.output().contains("went on"));

    let mut session = Session::open("app.ts", &[]);
    session.exceptions = vec!["all"];
    session.debug_app("");
    session.wait("the pause", |s| s.debug.is_paused());
    assert_eq!(session.debug.paused_location().unwrap().1, 18);
    session.continue_to_the_end();
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_pauses_in_a_process_the_program_starts() {
    let mut session = Session::open("child.js", &[(1, plain())]);
    session.debug_app("fork");
    session.wait_for_pause_at(1);
    assert!(session.debug.child_program().unwrap().starts_with("child.js ("), "{:?}", session.debug.child_program());
    let output = session.continue_to_the_end();
    assert!(output.contains("child: 42"), "{output}");
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_pauses_in_a_script_of_the_package_and_in_a_test() {
    let mut session = Session::open("app.ts", &[(9, plain())]);
    session.debug(fg_core::RunConfig { kind: fg_core::RunConfigKind::Task, task: "run dev".to_string(), ..Default::default() });
    session.wait_for_pause_at(9);
    session.continue_to_the_end();

    let mut session = Session::open("app.test.cjs", &[(3, plain())]);
    let filter = format!("{}::adds", session.doc.path.display());
    session.debug(fg_core::RunConfig { kind: fg_core::RunConfigKind::Tests, tests: filter, ..Default::default() });
    session.wait_for_pause_at(3);
    session.continue_to_the_end();
}

#[test]
#[ignore = "needs vscode-js-debug (FOXGARDEN_JS_DEBUG)"]
fn node_debug_stops_the_program_and_the_adapter() {
    let mut session = Session::open("app.ts", &[(7, plain())]);
    session.debug_app("");
    session.wait_for_pause_at(7);
    let folder = session.dir.path().to_path_buf();
    let left = || {
        let processes = std::fs::read_dir("/proc").unwrap().flatten();
        processes.filter(|process| std::fs::read_link(process.path().join("cwd")).is_ok_and(|cwd| cwd == folder)).count()
    };
    assert!(left() >= 2);
    session.debug.stop();
    session.build.stop();
    let deadline = Instant::now() + Duration::from_secs(5);
    while left() > 0 {
        assert!(Instant::now() < deadline, "{} processes are left", left());
        std::thread::sleep(Duration::from_millis(20));
    }
}
