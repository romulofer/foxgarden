//! Typing HTML: tags closing themselves, and (against a real server) the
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
        let node_modules = std::env::var("FOXGARDEN_NODE_MODULES").expect("FOXGARDEN_NODE_MODULES names an npm install's node_modules");
        let (dir, mut doc) = open_fixture(source, "index.html");
        std::os::unix::fs::symlink(node_modules, dir.path().join("node_modules")).unwrap();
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
        let parser = parsed(HTML, source);
        Self { _dir: dir, doc, parser, completion: None, lsp }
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
