use super::*;

use fg_core::Diagnostic;
use std::sync::mpsc::Sender;

const UNTIDY: &str = "class A{int x;}\n";
const TIDY: &str = "class A {\n    int x;\n}\n";

/// A tab on `A.java` whose formatter answers when the test says so.
struct Fixture {
    _dir: tempfile::TempDir,
    ctx: egui::Context,
    state: EditorState,
    parsers: Vec<Option<IncrementalParser>>,
    formatting: Formatting,
    errors: Option<String>,
    options: SaveOptions,
}

impl Fixture {
    fn new() -> Self {
        test_support::install_grammars();
        let (dir, mut doc) = test_support::temp_document("A.java", UNTIDY);
        let parsers = vec![tabs::open_parser_for(&mut doc)];
        let mut state = test_support::editor_state();
        state.open_tabs.push(doc);
        state.active_tab = Some(0);
        Self {
            _dir: dir,
            ctx: egui::Context::default(),
            state,
            parsers,
            formatting: Formatting::default(),
            errors: None,
            options: SaveOptions { format_on_save: true, ..SaveOptions::default() },
        }
    }

    fn doc(&mut self) -> &mut Document {
        &mut self.state.open_tabs[0]
    }

    fn text(&self) -> String {
        self.state.open_tabs[0].buffer.to_string()
    }

    fn on_disk(&self) -> String {
        std::fs::read_to_string(&self.state.open_tabs[0].path).unwrap()
    }

    fn start(&mut self, request: FormatRequest) -> Sender<Result<String, String>> {
        let (tx, rx) = channel();
        let (path, asked) = (self.state.open_tabs[0].path.clone(), self.text());
        self.formatting.running.push(Running { path, request, asked, answer: Answer::Program(rx) });
        tx
    }

    fn poll(&mut self) -> Vec<PathBuf> {
        self.formatting.poll(&self.ctx, &mut self.state, &mut self.parsers, &mut self.errors, &self.options)
    }
}

#[test]
fn what_was_asked_for_is_left_unsaved() {
    let mut f = Fixture::new();
    let answer = f.start(FormatRequest::Asked);
    assert!(f.poll().is_empty());
    assert!(f.formatting.wants_repaint(), "no answer yet");

    answer.send(Ok(TIDY.to_string())).unwrap();
    assert!(f.poll().is_empty());
    assert_eq!(f.text(), TIDY);
    assert!(f.doc().is_dirty());
    assert_eq!(f.on_disk(), UNTIDY);
    assert!(f.doc().lsp_sync_pending, "a server hears of the new text");
    assert_eq!(f.doc().detected_indent.map(|indent| indent.width), Some(4), "the file is indented now");
    assert!(!f.formatting.wants_repaint());
}

#[test]
fn a_saved_file_is_saved_again_once_formatted() {
    let mut f = Fixture::new();
    f.start(FormatRequest::Saved).send(Ok(TIDY.to_string())).unwrap();
    let path = f.doc().path.clone();
    assert_eq!(f.poll(), [path]);
    assert_eq!(f.on_disk(), TIDY);
    assert!(!f.doc().is_dirty());
    assert_eq!(f.doc().format_request, None, "that save asks for nothing");
}

#[test]
fn a_file_that_is_tidy_already_is_not_touched() {
    let mut f = Fixture::new();
    let revision = f.doc().buffer.revision();
    f.start(FormatRequest::Saved).send(Ok(UNTIDY.to_string())).unwrap();
    assert!(f.poll().is_empty());
    assert_eq!(f.doc().buffer.revision(), revision);
}

#[test]
fn an_answer_to_an_older_text_is_dropped() {
    for (request, asked_again) in [(FormatRequest::Asked, Some(FormatRequest::Asked)), (FormatRequest::Saved, None)] {
        let mut f = Fixture::new();
        let answer = f.start(request);
        let typed = format!("{UNTIDY}// typed\n");
        f.doc().buffer.replace(ropey::Rope::from_str(&typed));
        answer.send(Ok(TIDY.to_string())).unwrap();
        assert!(f.poll().is_empty());
        assert_eq!(f.text(), typed);
        assert_eq!(f.doc().format_request, asked_again);
    }
}

/// Typing went over what was selected.
#[test]
fn a_selection_is_not_formatted_anew_after_typing() {
    let mut f = Fixture::new();
    let answer = f.start(FormatRequest::Selection(vec![(0, 0)]));
    f.doc().buffer.replace(ropey::Rope::from_str("class B {}\n"));
    answer.send(Ok(TIDY.to_string())).unwrap();
    f.poll();
    assert_eq!(f.text(), "class B {}\n");
    assert_eq!(f.doc().format_request, None);
}

#[test]
fn an_answer_is_cut_down_to_the_selected_lines() {
    let asked = "a  b\nc  d\n";
    let cut_down = |result: Result<String, String>| {
        let (tx, rx) = channel();
        tx.send(result).unwrap();
        keep_to_lines(&egui::Context::default(), Answer::Program(rx), asked.to_string(), vec![(1, 1)], None).wait(asked)
    };
    assert_eq!(cut_down(Ok("a b\nc d\n".to_string())), Ok("a  b\nc d\n".to_string()));
    assert_eq!(cut_down(Err("no".to_string())), Err("no".to_string()));
    assert_eq!(cut_down(Ok("c d\na b\n".to_string())), Err(t().editor.only_the_whole_file_formats.to_string()));

    let (tx, rx) = channel();
    let at = |line: u32, character: u32| serde_json::json!({ "line": line, "character": character });
    let edit = |line: u32| serde_json::json!({ "range": { "start": at(line, 1), "end": at(line, 3) }, "newText": " " });
    tx.send(Ok(serde_json::json!([edit(0), edit(1)]))).unwrap();
    let answer = keep_to_lines(&egui::Context::default(), Answer::Server(rx), asked.to_string(), vec![(0, 0)], None);
    assert_eq!(answer.wait(asked), Ok("a b\nc  d\n".to_string()), "a server's as well");
}

#[test]
fn a_failure_is_told_unless_code_that_is_not_finished_was_saved() {
    let problem = Diagnostic { range: 0..1, severity: fg_core::Severity::Error, message: "syntax".to_string(), server: None };
    for (request, unfinished, told) in [
        (FormatRequest::Asked, true, true),
        (FormatRequest::Saved, false, true),
        (FormatRequest::Saved, true, false),
    ] {
        let mut f = Fixture::new();
        f.doc().diagnostics = if unfinished { vec![problem.clone()] } else { Vec::new() };
        f.start(request.clone()).send(Err("'}' expected".to_string())).unwrap();
        f.poll();
        assert_eq!(f.errors.is_some_and(|error| error.contains("A.java") && error.contains("'}' expected")), told, "{request:?} {unfinished}");
    }
}

#[test]
fn a_failure_names_the_file_once() {
    let mut f = Fixture::new();
    let error = format!("{}: SyntaxError (2:1)", f.doc().path.display());
    f.start(FormatRequest::Asked).send(Err(error)).unwrap();
    f.poll();
    assert_eq!(f.errors, Some(msg::failed_to_format("A.java", "SyntaxError (2:1)")));
}

#[test]
fn a_file_closed_in_the_meantime_is_left_alone() {
    let mut f = Fixture::new();
    f.start(FormatRequest::Saved).send(Ok(TIDY.to_string())).unwrap();
    f.state.close_tab(0);
    f.parsers.clear();
    assert!(f.poll().is_empty());
    assert_eq!(f.errors, None);
}

#[test]
fn a_servers_answer_is_edits_or_nothing() {
    let (tx, rx) = channel();
    let answer = Answer::Server(rx);
    let at = |character: u32| serde_json::json!({ "line": 0, "character": character });
    tx.send(Ok(serde_json::json!([{ "range": { "start": at(1), "end": at(3) }, "newText": " " }]))).unwrap();
    assert_eq!(answer.poll("a  b"), Some(Ok("a b".to_string())));
    tx.send(Ok(serde_json::Value::Null)).unwrap();
    assert_eq!(answer.poll("a  b"), Some(Ok("a  b".to_string())));
    tx.send(Err(ResponseError { code: -32603, message: "no".to_string() })).unwrap();
    assert_eq!(answer.poll("a  b"), Some(Err("no".to_string())));
}

#[test]
fn a_file_nothing_formats_is_told_only_to_who_asked() {
    for (request, told) in [(FormatRequest::Asked, true), (FormatRequest::Saved, false)] {
        let mut f = Fixture::new();
        f.doc().format_request = Some(request);
        let mut lsp = LspState::default();
        f.formatting.start_requested(&f.ctx, &mut f.state, &mut lsp, IndentSettings::default(), &mut f.errors);
        assert_eq!(f.doc().format_request, None);
        assert!(!f.formatting.wants_repaint());
        assert_eq!(f.errors.is_some_and(|error| error.contains("A.java")), told);
    }
}

#[cfg(unix)]
mod programs {
    use super::*;

    fn sh(script: &str, text: &str, time_limit: Duration) -> Result<String, String> {
        run(&CommandSpec::new("sh", "/").args(["-c", script]), text.to_string(), FormatRequest::Asked, time_limit)
    }

    /// More than any pipe holds: neither side may wait for the other.
    #[test]
    fn a_long_text_goes_through() {
        let text = "a line of text\n".repeat(100_000);
        assert_eq!(sh("cat", &text, TIME_LIMIT), Ok(text));
    }

    #[test]
    fn the_first_line_of_what_went_wrong_is_told() {
        let script = "echo; echo '[error] a.ts: SyntaxError (2:1)' >&2; echo '[error]   1 | x' >&2; exit 2";
        assert_eq!(sh(script, "x", TIME_LIMIT), Err("a.ts: SyntaxError (2:1)".to_string()));
        assert!(sh("exit 3", "x", TIME_LIMIT).unwrap_err().contains('3'));
    }

    #[test]
    fn what_biome_says_is_read_below_its_heading() {
        let script = "echo '/p/a.ts:1:10 parse ━━━━━━' >&2; echo >&2; echo '  × Expected a type.' >&2; exit 1";
        assert_eq!(sh(script, "x", TIME_LIMIT), Err("Expected a type.".to_string()));
    }

    #[test]
    fn a_file_the_formatter_is_told_to_leave_alone_is_saved_without_a_word() {
        let command = CommandSpec::new("sh", "/").args(["-c", "cat; echo 'a.ts is ignored.' >&2; exit 1"]);
        let format = |request| run(&command, "x".to_string(), request, TIME_LIMIT);
        assert_eq!(format(FormatRequest::Saved), Ok("x".to_string()));
        assert_eq!(format(FormatRequest::Asked), Err("a.ts is ignored.".to_string()));
    }

    #[test]
    fn a_program_that_writes_nothing_does_not_empty_the_file() {
        assert!(sh("cat > /dev/null", "x", TIME_LIMIT).is_err());
        assert_eq!(sh("cat", "\n", TIME_LIMIT), Ok("\n".to_string()));
    }

    #[test]
    fn one_that_never_answers_is_stopped() {
        let started = std::time::Instant::now();
        assert_eq!(sh("sleep 60", "x", Duration::from_millis(100)), Err(msg::program_timed_out("sh")));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_program_that_is_not_there_is_named() {
        let command = CommandSpec::new("/nowhere/prettier", "/");
        assert!(run(&command, String::new(), FormatRequest::Asked, TIME_LIMIT).unwrap_err().starts_with("prettier: "));
    }
}

#[test]
fn the_lines_of_every_caret_are_formatted_and_no_other() {
    let asked = "a  b\nc  d\ne  f\ng  h\n";
    let formatted = "a b\n\nc d\ne f\ng h\n";
    let (tx, rx) = channel();
    tx.send(Ok(formatted.to_string())).unwrap();
    let kept = keep_to_lines(&egui::Context::default(), Answer::Program(rx), asked.to_string(), vec![(0, 0), (3, 3)], None);
    assert_eq!(kept.wait(asked), Ok("a b\nc  d\ne  f\ng h\n".to_string()));
}

#[test]
#[cfg(unix)]
fn a_fine_exit_code_is_no_failure() {
    let command = |script: &str| CommandSpec::new("sh", "/").args(["-c", script]);
    let of = |command: CommandSpec| run(&command, "a".to_string(), FormatRequest::Asked, TIME_LIMIT);
    let script = "cat >/dev/null; echo b; echo 'error: a name is wrong' >&2; exit 1";
    assert_eq!(of(command(script)), Err("a name is wrong".to_string()));
    assert_eq!(of(command(script).fine_exit_code(1)), Ok("b\n".to_string()));
    assert_eq!(of(command("echo 'no Java' >&2; exit 1").fine_exit_code(1)), Err("no Java".to_string()), "nothing was written");
}
