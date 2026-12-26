use super::*;

use fg_extension::{LintFix, SaveEdit};
use std::sync::mpsc::Sender;

const SOURCE: &str = "class A {\n    int x;\n    int y;\n}\n";

/// A tab on `A.java` whose linter answers when the test says so.
struct Fixture {
    _dir: tempfile::TempDir,
    ctx: egui::Context,
    state: EditorState,
    linting: Linting,
    errors: Option<String>,
}

impl Fixture {
    fn new() -> Self {
        test_support::install_grammars();
        let (dir, doc) = test_support::temp_document("A.java", SOURCE);
        let mut state = test_support::editor_state();
        state.open_tabs.push(doc);
        state.active_tab = Some(0);
        Self { _dir: dir, ctx: egui::Context::default(), state, linting: Linting::default(), errors: None }
    }

    fn doc(&mut self) -> &mut Document {
        &mut self.state.open_tabs[0]
    }

    /// As if the linter had just been started, on the text as it is.
    fn start(&mut self) -> Sender<Vec<Answer>> {
        let (tx, rx) = channel();
        let doc = &self.state.open_tabs[0];
        self.linting.checked.insert(doc.path.clone(), doc.saved_buffer.clone());
        let (path, asked) = (doc.path.clone(), doc.buffer.to_string());
        self.linting.running.push(Running { path, asked, answers: rx, is_unwanted: Arc::default() });
        tx
    }

    fn found(&mut self, found: Vec<LintFinding>) {
        self.start().send(answer(Ok(found))).unwrap();
        self.update(true);
    }

    fn update(&mut self, enabled: bool) {
        self.linting.update(&self.ctx, &mut self.state, enabled, &mut self.errors);
    }

    fn edit(&mut self, new_text: &str) {
        let doc = &mut self.state.open_tabs[0];
        let old_text = doc.buffer.to_string();
        move_marks(doc, &syntax::diff_edit(&old_text, new_text));
        doc.buffer.replace(Rope::from_str(new_text));
    }

    /// The text under each mark.
    fn marked(&self) -> Vec<String> {
        let doc = &self.state.open_tabs[0];
        let text = doc.buffer.to_string();
        doc.analyzer_diagnostics.get(MARKS).into_iter().flatten().map(|mark| text[mark.range.clone()].to_string()).collect()
    }
}

fn answer(found: Result<Vec<LintFinding>, String>) -> Vec<Answer> {
    vec![("ESLint".to_string(), found)]
}

/// A problem with the first `name` in `SOURCE`, mended by writing `z`.
fn finding(name: &str) -> LintFinding {
    let start = SOURCE.find(name).unwrap();
    let end = start + name.len();
    LintFinding {
        range: start..end,
        severity: ProblemSeverity::Warning,
        message: "no".to_string(),
        rule: Some("short-names".to_string()),
        is_syntax: false,
        fixes: vec![LintFix { title: None, edits: vec![SaveEdit { start, end, text: "z".to_string() }], is_automatic: true }],
    }
}

#[test]
fn what_was_found_is_marked_with_its_rule_and_can_be_mended() {
    let mut f = Fixture::new();
    f.found(vec![finding("x"), finding("y")]);
    assert_eq!(f.marked(), ["x", "y"]);
    let doc = f.doc();
    assert_eq!(doc.analyzer_diagnostics[MARKS][0].message, "no (short-names)");
    let titles: Vec<&str> = fixes_on_line(doc, 1).map(|fix| fix.title.as_str()).collect();
    assert_eq!(titles, [msg::fix_lint_problem("short-names")]);
    assert_eq!(fixes_on_line(doc, 0).count(), 0);
    let mended = fg_extension::apply_save_edits(SOURCE, &all_fixes(doc).unwrap()).unwrap();
    assert_eq!(mended, SOURCE.replace(['x', 'y'], "z"));
}

#[test]
fn marks_follow_their_code_and_go_when_it_is_edited() {
    let mut f = Fixture::new();
    f.found(vec![finding("x"), finding("y")]);
    f.edit(&format!("// a comment\n{SOURCE}"));
    assert_eq!(f.marked(), ["x", "y"]);
    f.edit(&format!("// a comment\n{}", SOURCE.replace('x', "xs")));
    assert_eq!(f.marked(), ["y"]);
    let text = f.doc().buffer.to_string();
    let [fix] = f.doc().lint_fixes.as_slice() else { panic!("the other went with its mark") };
    assert_eq!(&text[fix.edits[0].start..fix.edits[0].end], "y");
}

#[test]
fn what_was_typed_while_the_linter_ran_moves_the_marks() {
    let mut f = Fixture::new();
    let late = f.start();
    f.doc().buffer.replace(Rope::from_str(&SOURCE.replace("int x", "long x")));
    late.send(answer(Ok(vec![finding("x"), finding("y")]))).unwrap();
    f.update(true);
    assert_eq!(f.marked(), ["x", "y"]);
}

#[test]
fn a_fix_goes_when_only_what_it_would_change_is_edited() {
    let mut f = Fixture::new();
    let mut far = finding("x");
    far.fixes[0].edits.push(finding("y").fixes[0].edits[0].clone());
    f.found(vec![far]);
    f.edit(&SOURCE.replace("int y", "int q"));
    assert_eq!(f.marked(), ["x"]);
    assert!(f.doc().lint_fixes.is_empty());
}

#[test]
fn a_file_is_checked_once_for_each_save() {
    let mut f = Fixture::new();
    let is_checked = |f: &Fixture| {
        let doc = &f.state.open_tabs[0];
        f.linting.checked.get(&doc.path).is_some_and(|checked| checked.is_instance(&doc.saved_buffer))
    };
    assert!(!is_checked(&f));
    f.update(true);
    assert!(is_checked(&f), "nothing checks Java, which is not asked again");
    assert!(!f.doc().is_linted);

    f.edit("class B {}\n");
    assert!(is_checked(&f), "not for each key");
    f.doc().save(&fg_core::SaveOptions::default()).unwrap();
    assert!(!is_checked(&f));
    f.update(true);
    let path = f.doc().path.clone();
    f.linting.check_again(&path);
    assert!(!is_checked(&f));
}

#[test]
fn turned_off_it_takes_its_marks_along() {
    let mut f = Fixture::new();
    f.found(vec![finding("x")]);
    f.doc().is_linted = true;
    let late = f.start();
    f.update(false);
    assert!(f.marked().is_empty() && f.doc().lint_fixes.is_empty() && !f.doc().is_linted);
    assert!(late.send(Vec::new()).is_err(), "nobody waits for it");
}

#[test]
fn a_linter_that_fails_is_told_of_once() {
    let mut f = Fixture::new();
    f.found(vec![finding("x")]);
    f.start().send(answer(Err("bad config".to_string()))).unwrap();
    f.update(true);
    assert_eq!(f.errors.take(), Some(msg::linter_failed("ESLint", "bad config")));
    assert!(f.marked().is_empty());
    f.start().send(answer(Err("bad config".to_string()))).unwrap();
    f.update(true);
    assert_eq!(f.errors, None);
}

#[test]
fn a_syntax_error_the_editor_knows_of_is_not_told_twice() {
    for known in [false, true] {
        let mut f = Fixture::new();
        if known {
            f.doc().diagnostics = vec![Diagnostic { range: 0..1, severity: Severity::Error, message: "syntax".to_string(), server: None }];
        }
        f.found(vec![LintFinding { is_syntax: true, ..finding("x") }]);
        assert_eq!(f.marked().is_empty(), known);
    }
}

#[test]
fn a_mark_is_on_one_line_and_never_empty() {
    let text = "ab\r\né\n";
    assert_eq!(painted_range(text, &(0..text.len())), 0..3);
    assert_eq!(painted_range(text, &(1..1)), 1..2);
    assert_eq!(painted_range(text, &(2..2)), 1..2, "at the end of a line, what is before it");
    assert_eq!(painted_range(text, &(4..4)), 4..6);
    assert_eq!(painted_range(text, &(99..99)), text.len()..text.len());
}

#[test]
fn fixes_that_overlap_are_not_applied_together() {
    let mut f = Fixture::new();
    f.found(vec![finding("x")]);
    assert_eq!(all_fixes(f.doc()), None, "that is the one already offered");
    let mut by_hand = finding("y");
    by_hand.fixes[0].is_automatic = false;
    f.found(vec![finding("int x;"), finding("x"), finding("int"), by_hand]);
    let edits = all_fixes(f.doc()).unwrap();
    assert_eq!(fg_extension::apply_save_edits(SOURCE, &edits).unwrap().matches('z').count(), 1);
}

#[test]
fn what_each_linter_found_is_marked_whatever_becomes_of_the_others() {
    let mut f = Fixture::new();
    let answers = vec![
        ("ESLint".to_string(), Ok(vec![finding("x")])),
        ("Ruff".to_string(), Err("bad config".to_string())),
        ("Biome".to_string(), Ok(vec![finding("y")])),
    ];
    f.start().send(answers).unwrap();
    f.update(true);
    assert_eq!(f.marked(), ["x", "y"]);
    assert_eq!(f.errors, Some(msg::linter_failed("Ruff", "bad config")));
}

#[test]
fn a_changed_configuration_has_the_file_checked_again() {
    let mut f = Fixture::new();
    f.update(true);
    let changed = |f: &mut Fixture, name: &str| f.linting.files_changed(&f.state.languages, [PathBuf::from("/p").join(name)].iter());
    changed(&mut f, "B.java");
    assert!(!f.linting.checked.is_empty());
    changed(&mut f, "eslint.config.js");
    assert!(f.linting.checked.is_empty());
}

#[test]
fn a_linter_ends_with_its_file() {
    let mut f = Fixture::new();
    let _answer = f.start();
    let is_unwanted = f.linting.running[0].is_unwanted.clone();
    f.update(true);
    assert!(!is_unwanted.load(Ordering::Relaxed));
    f.state.open_tabs.clear();
    f.state.active_tab = None;
    f.update(true);
    assert!(is_unwanted.load(Ordering::Relaxed) && f.linting.running.is_empty());
}
