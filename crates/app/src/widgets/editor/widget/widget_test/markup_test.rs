//! Typing HTML, JSX and Svelte: tags closing themselves, and (against a real server) the
//! completion of tags, attributes and values. Driven through `typing_session`
//! so the keystrokes also go through auto-pairing.

use super::common_test::*;
use fg_core::Language;

use std::sync::Arc;

use egui::Event;
use fg_core::Document;
use syntax::IncrementalParser;

use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;

const HTML: Language = Language::new("html");
const TSX: Language = Language::new("typescriptreact");
const SVELTE: Language = Language::new("svelte");

/// Runs `frames` on `doc` with the caret at `caret`.
fn run(
    doc: &mut Document,
    parser: &mut Option<IncrementalParser>,
    completion: &mut Option<CompletionState>,
    lsp: &mut crate::lsp_state::LspState,
    caret: usize,
    frames: Vec<Vec<Event>>,
) {
    typing_session(
        doc,
        parser,
        None,
        completion,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        lsp,
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        caret,
        frames,
    );
}

fn typed(text: &str) -> Vec<Vec<Event>> {
    text.chars().map(|c| vec![Event::Text(c.to_string())]).collect()
}

/// The text after typing `frames` at the `|` of `marked`, with no server.
fn after(filename: &str, language: Language, marked: &str, frames: Vec<Vec<Event>>) -> String {
    let caret = marked.find('|').expect("a caret marker");
    let source = marked.replacen('|', "", 1);
    let (_dir, mut doc) = open_fixture(&source, filename);
    let mut parser = parsed(language, &source);
    run(&mut doc, &mut parser, &mut None, &mut crate::lsp_state::LspState::default(), caret, frames);
    doc.buffer.to_string()
}

#[test]
fn typing_a_start_tag_closes_it_and_leaves_the_caret_inside() {
    assert_eq!(after("a.html", HTML, "|", typed("<b>x")), "<b>x</b>");
    assert_eq!(after("a.html", HTML, "<ul>|</ul>", typed("<li>x")), "<ul><li>x</li></ul>");
    assert_eq!(after("a.html", HTML, "|", typed("<br>x")), "<br>x");
}

#[test]
fn typing_an_end_tags_slash_names_it_and_moves_past_it() {
    assert_eq!(after("a.html", HTML, "<b>x|", typed("</y")), "<b>x</b>y");
    assert_eq!(after("a.html", HTML, "|", typed("<b>x</y")), "<b>x</b>y", "the one already written is typed over");
}

#[test]
fn typing_a_component_closes_its_tags_and_leaves_types_alone() {
    let component = |body: &str| format!("const A = () => (\n  {body}\n);\n");
    let typed_in = |body: &str, text: &str| after("a.tsx", TSX, &component(body), typed(text));
    assert_eq!(typed_in("|", "<Card title=\"a\"><p>x"), component("<Card title=\"a\"><p>x</p></Card>"));
    assert_eq!(typed_in("|", "<>x</y"), component("<>x</>y"));
    assert_eq!(typed_in("<ul>|</ul>", "{b.map((c) => <li>c</"), component("<ul>{b.map((c) => <li>c</li>)}</ul>"));
    assert_eq!(after("a.tsx", TSX, "const a = useState|;", typed("<Order>(")), "const a = useState<Order>();");
}

#[test]
fn typing_a_svelte_block_closes_its_tags_and_the_block() {
    assert_eq!(after("A.svelte", SVELTE, "|", typed("{#if a}<Link>x</{/;")), "{#if a}<Link>x</Link>{/if};");
}

#[test]
fn a_class_being_typed_lists_the_files_own_names() {
    for (filename, language, marked) in [
        ("A.svelte", SVELTE, "<p class=\"|\">x</p>\n<style>\n  .card-title { color: red; }\n</style>\n"),
        ("a.tsx", TSX, "const A = () => <b className=\"card-title\"><p className=\"|\" /></b>;\n"),
    ] {
        let caret = marked.find('|').expect("a caret marker");
        let source = marked.replacen('|', "", 1);
        let (_dir, mut doc) = open_fixture(&source, filename);
        let mut parser = parsed(language, &source);
        let mut completion = None;
        let mut lsp = crate::lsp_state::LspState::default();
        run(&mut doc, &mut parser, &mut completion, &mut lsp, caret, typed("card-t"));
        let text = doc.buffer.to_string();
        let rows = completion.as_ref().map(|state| state.visible(&text, caret + 6)).unwrap_or_default();
        assert!(rows.iter().any(|row| row.label == "card-title"), "{filename}: {rows:?}");
    }
}

#[test]
fn undo_takes_back_only_the_end_tag() {
    let mut undo = key_event(egui::Key::Z);
    if let Event::Key { modifiers, .. } = &mut undo {
        *modifiers = egui::Modifiers::COMMAND;
    }
    let mut frames = typed("<b>");
    frames.push(vec![undo]);
    assert_eq!(after("a.html", HTML, "|", frames), "<b>");
}

#[test]
fn a_pasted_tag_and_another_languages_angle_brackets_are_left_alone() {
    assert_eq!(after("a.html", HTML, "|", vec![vec![Event::Paste(">".to_string())]]), ">");
    assert_eq!(after("A.java", Language::Java, "class A { List| }", typed("<B>")), "class A { List<B> }");
}

/// A document whose language server is running, for the real-server tests.
#[cfg(unix)]
struct Served {
    _dir: tempfile::TempDir,
    doc: Document,
    parser: Option<IncrementalParser>,
    completion: Option<CompletionState>,
    lsp: crate::lsp_state::LspState,
}

#[cfg(unix)]
impl Served {
    fn open(source: &str) -> Self {
        Self::open_as("index.html", HTML, source)
    }

    fn open_as(filename: &str, language: Language, source: &str) -> Self {
        let node_modules = std::env::var("FOXGARDEN_NODE_MODULES").expect("FOXGARDEN_NODE_MODULES names an npm install's node_modules");
        let (dir, mut doc) = open_fixture(source, filename);
        std::os::unix::fs::symlink(node_modules, dir.path().join("node_modules")).unwrap();
        std::fs::write(dir.path().join("tsconfig.json"), r#"{"compilerOptions":{"jsx":"react-jsx"}}"#).unwrap();
        let settings = crate::lsp_settings::LspSettings { enabled: true, ..Default::default() };
        let wake: crate::lsp_client::Waker = Arc::new(|| {});
        let mut lsp = crate::lsp_state::LspState::default();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !lsp.serves(&doc) {
            let errors =
                lsp.sync(&settings, Some(dir.path()), std::slice::from_mut(&mut doc), test_support::languages(), &wake);
            assert!(errors.is_empty(), "{errors:?}");
            assert!(std::time::Instant::now() < deadline, "the server never got ready");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let parser = parsed(language, source);
        Self { _dir: dir, doc, parser, completion: None, lsp }
    }

    /// Waits until the server lists `label` right after `context`: while
    /// TypeScript 6 and older load the project, one that knows only the open
    /// file answers.
    fn wait_for(&mut self, context: &str, label: &str) {
        let byte = self.text().find(context).expect("the context") + context.len();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let asked = self.lsp.request_completion(&mut self.doc, byte, crate::lsp_state::CompletionTrigger::Typing);
            let answer = asked.expect("a running server").recv_timeout(std::time::Duration::from_secs(20));
            let answer = answer.expect("an answer").unwrap_or_default();
            if answer["items"].as_array().is_some_and(|items| items.iter().any(|item| item["label"] == label)) {
                return;
            }
            assert!(std::time::Instant::now() < deadline, "the server never listed `{label}`");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    /// Types `text` right after `context`, then waits for the server.
    fn type_after(&mut self, context: &str, text: &str) {
        self.frames(context, typed(text));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while self.completion.as_ref().is_some_and(CompletionState::has_pending_lsp) {
            assert!(std::time::Instant::now() < deadline, "the server never answered");
            std::thread::sleep(std::time::Duration::from_millis(20));
            self.completion.as_mut().unwrap().poll_lsp();
        }
    }

    /// Accepts the row `label` with the caret right after `context`.
    fn accept(&mut self, context: &str, label: &str) {
        let text = self.doc.buffer.to_string();
        let caret = text.find(context).expect("the context") + context.len();
        let state = self.completion.as_ref().unwrap_or_else(|| panic!("no popup for `{label}` in {text}"));
        let rows = state.visible(&text, caret);
        let at = rows.iter().position(|row| row.label == label);
        let at = at.unwrap_or_else(|| panic!("no `{label}` among {} rows in {text}", rows.len()));
        let mut frames = vec![vec![key_event(egui::Key::ArrowDown)]; at];
        frames.push(vec![key_event(egui::Key::Enter)]);
        self.frames(context, frames);
        self.type_after("", "");
    }

    fn frames(&mut self, context: &str, frames: Vec<Vec<Event>>) {
        if frames.is_empty() {
            return;
        }
        let caret = self.doc.buffer.to_string().find(context).expect("the context") + context.len();
        run(&mut self.doc, &mut self.parser, &mut self.completion, &mut self.lsp, caret, frames);
    }

    fn text(&self) -> String {
        self.doc.buffer.to_string()
    }
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn html_is_completed_by_a_real_server_from_the_first_character() {
    let mut page = Served::open("");
    page.type_after("", "<");
    page.accept("<", "input");
    assert_eq!(page.text(), "<input>");

    page.type_after("<input", " t");
    page.accept("<input t", "type");
    assert_eq!(page.text(), "<input type=\"\">");
    // The values are listed without another keystroke.
    page.accept("<input type=\"", "datetime-local");
    assert_eq!(page.text(), "<input type=\"datetime-local\">");

    page.type_after("<input type=\"datetime-local\"", " aria-la");
    page.accept("aria-la", "aria-label");
    assert_eq!(page.text(), "<input type=\"datetime-local\" aria-label=\"\">");
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn css_inside_a_page_is_completed_by_a_real_server() {
    let mut page = Served::open("<style>\na {  }\n</style>\n");
    page.type_after("a { ", "disp");
    page.accept("a { disp", "display");
    assert_eq!(page.text(), "<style>\na { display: ; }\n</style>\n");
    page.accept("display: ", "flex");
    assert_eq!(page.text(), "<style>\na { display: flex; }\n</style>\n");
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn plain_text_in_a_page_opens_no_tag_list() {
    let mut page = Served::open("<p></p>");
    page.type_after("<p>", "d");
    assert!(page.completion.is_none());
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of the web language servers and @types/react; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn jsx_is_completed_by_a_real_server_from_the_first_character() {
    let mut page = Served::open_as(
        "a.tsx",
        TSX,
        "const Card = (p: { kind: 'big' | 'small' }) => <p>{p.kind}</p>;\nconst A = () => ();\n",
    );
    page.wait_for("<p", "button");
    page.type_after("A = () => (", "<Ca");
    page.accept("A = () => (<Ca", "Card");
    page.type_after("(<Card", " ki");
    page.accept("(<Card ki", "kind");
    page.type_after("(<Card kind", "=\"");
    page.accept("(<Card kind=\"", "small");
    page.type_after("(<Card kind=\"small\"", ">");
    page.type_after("(<Card kind=\"small\">", "<b");
    page.accept("(<Card kind=\"small\"><b", "button");
    page.type_after("<button", " aria-la");
    page.accept("<button aria-la", "aria-label");
    assert!(page.text().ends_with("A = () => (<Card kind=\"small\"><button aria-label></Card>);\n"), "{}", page.text());
}

#[cfg(unix)]
#[test]
#[ignore = "needs an npm install of svelte-language-server and typescript; set FOXGARDEN_NODE_MODULES and run with --ignored"]
fn svelte_is_completed_by_a_real_server_from_the_first_character() {
    let mut page = Served::open_as("A.svelte", SVELTE, "<script>\n  let a = 1;\n</script>\n\n");
    page.type_after("</script>\n\n", "<");
    page.accept("</script>\n\n<", "input");
    page.type_after("<input", " t");
    page.accept("<input t", "type");
    page.accept("<input type=\"", "checkbox");
    page.type_after("<input type=\"checkbox\"", " bind:ch");
    page.accept("bind:ch", "bind:checked");
    page.type_after("</script>\n\n", "{#");
    page.accept("</script>\n\n{#", "if");
    assert!(page.text().ends_with("\n\n{#if}<input type=\"checkbox\" bind:checked={}>"), "{}", page.text());
}
