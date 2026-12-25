//! A completion popup opened before the language server can answer for it:
//! while it starts, starts again, or still imports the project.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::super::*;
use super::common_test::*;
use super::completion_test::{type_in_foo_java, visible_labels};
use crate::lsp_state::lsp_state_test::led_server_test::LedServer;

/// The editor on a file, beside a server the test leads.
struct Editor {
    _dir: tempfile::TempDir,
    doc: Document,
    parser: Option<IncrementalParser>,
    completion: Option<CompletionState>,
    server: LedServer,
    /// In bytes, which are characters here.
    caret: usize,
}

impl Editor {
    /// Opens `source` as `Foo.java` with the caret at its `|`. The server has
    /// started and is not ready; `reply` is its answer to a completion request.
    fn open(source: &str, reply: Value) -> Self {
        Self::open_file("Foo.java", Language::Java, source, reply)
    }

    fn open_file(name: &str, language: Language, source: &str, reply: Value) -> Self {
        let caret = source.find('|').expect("the source marks the caret");
        let source = source.replace('|', "");
        let (dir, doc) = open_fixture(&source, name);
        let server = LedServer::starting(dir.path(), reply);
        Self { _dir: dir, doc, parser: parsed(language, &source), completion: None, server, caret }
    }

    fn frames(&mut self, frames: Vec<Vec<egui::Event>>) {
        let before = self.text().len();
        typing_session(
            &mut self.doc,
            &mut self.parser,
            None,
            &mut self.completion,
            &mut crate::panels::config_properties::ConfigPropertiesState::default(),
            &mut self.server.lsp,
            &mut FindReferencesState::default(),
            &mut RenameBox::default(),
            &mut CodeActionGutter::default(),
            self.caret,
            frames,
        );
        self.caret = self.caret + self.text().len() - before;
    }

    fn type_text(&mut self, text: &str) {
        self.frames(typed_frames(text));
    }

    /// Runs frames without input until nothing is asked anymore.
    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut quiet = 0;
        while quiet < 3 {
            assert!(Instant::now() < deadline, "the popup keeps asking: {:?}", self.server.asked());
            self.frames(vec![vec![]]);
            quiet = if self.completion.as_ref().is_some_and(CompletionState::has_pending_lsp) { 0 } else { quiet + 1 };
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn text(&self) -> String {
        self.doc.buffer.to_string()
    }

    fn labels(&self) -> Vec<String> {
        let state = self.completion.as_ref();
        state.map(|state| visible_labels(state, &self.text(), self.caret)).unwrap_or_default()
    }
}

fn list(incomplete: bool, items: Value) -> Value {
    json!({"isIncomplete": incomplete, "items": items})
}

fn array_list() -> Value {
    list(false, json!([{"label": "ArrayList - java.util", "detail": "java.util.ArrayList"}]))
}

fn lombok_data() -> Value {
    list(false, json!([{"label": "Data - lombok", "detail": "lombok.Data"}]))
}

const IN_A_CLASS: &str = "package a;\n\nclass Foo {\n    |\n}\n";
const IMPORT: &str = "package a;\n\nimport |\n\nclass Foo {}\n";
const ABOVE_A_CLASS: &str = "package a;\n\n|\nclass Foo {}\n";

#[test]
fn a_word_typed_while_the_server_starts_is_completed_once_it_is_ready() {
    let mut editor = Editor::open(IN_A_CLASS, array_list());
    editor.type_text("Arra");
    editor.settle();
    assert!(editor.labels().is_empty());
    assert!(editor.server.asked().is_empty());

    editor.server.initialized();
    editor.settle();
    assert_eq!(editor.labels(), ["ArrayList"]);
    assert_eq!(editor.server.asked(), ["3:8"], "asked once, for the word as it is");
}

#[test]
fn an_import_typed_while_the_server_starts_is_completed_once_it_is_ready() {
    for typed in ["lombok.", "lombok.Da"] {
        let mut editor = Editor::open(IMPORT, lombok_data());
        editor.type_text(typed);
        editor.settle();
        editor.server.initialized();
        editor.settle();
        assert_eq!(editor.labels(), ["Data"], "{typed}");
    }
}

/// jdt.ls writes the `;` itself, in the place of what was typed of the name.
#[test]
fn accepting_an_imported_name_leaves_one_import_line() {
    let data = json!({
        "label": "Data - lombok",
        "detail": "lombok.Data",
        "textEdit": {
            "range": {"start": {"line": 2, "character": 14}, "end": {"line": 2, "character": 16}},
            "newText": "Data;",
        },
    });
    let mut editor = Editor::open(IMPORT, list(false, json!([data])));
    editor.type_text("lombok.Da");
    editor.server.initialized();
    editor.settle();
    editor.type_text("\n");
    assert_eq!(editor.text(), "package a;\n\nimport lombok.Data;\n\nclass Foo {}\n");
}

#[test]
fn an_empty_reply_from_a_server_still_importing_is_not_its_last_word() {
    let mut editor = Editor::open(IMPORT, list(false, json!([])));
    editor.server.initialized();
    editor.server.importing();
    editor.type_text("lombok.Da");
    editor.settle();
    assert!(editor.labels().is_empty());
    let asked = editor.server.asked().len();

    editor.server.answers_with(lombok_data());
    editor.server.service_ready();
    editor.settle();
    assert_eq!(editor.labels(), ["Data"]);
    assert_eq!(editor.server.asked().len(), asked + 1);
}

#[test]
fn a_popup_open_while_the_server_restarts_gets_the_new_ones_items() {
    let mut editor = Editor::open(IN_A_CLASS, array_list());
    editor.type_text("Arra");
    editor.server.initialized();
    editor.server.restart();
    editor.settle();
    assert!(editor.labels().is_empty());

    editor.server.initialized();
    editor.settle();
    assert_eq!(editor.labels(), ["ArrayList"]);
}

/// The annotations an extension knows show at once; the server adds its own
/// when it can, and says nothing twice.
#[test]
fn an_annotation_popup_gets_the_servers_items_beside_the_known_ones() {
    let import = json!({"range": {"start": {"line": 0, "character": 10}, "end": {"line": 0, "character": 10}},
        "newText": "\n\nimport lombok.Data;"});
    let items = json!([
        {"label": "DataAmount - jdk.jfr", "detail": "jdk.jfr.DataAmount"},
        {"label": "Data - lombok", "detail": "lombok.Data", "additionalTextEdits": [import]},
    ]);
    let mut editor = Editor::open(ABOVE_A_CLASS, list(false, items));
    editor.type_text("@Da");
    editor.settle();
    assert!(editor.labels().iter().any(|label| label == "Data"), "{:?}", editor.labels());

    editor.server.initialized();
    editor.settle();
    let labels = editor.labels();
    assert!(labels.iter().any(|label| label == "DataAmount"), "{labels:?}");
    assert_eq!(labels.iter().filter(|label| *label == "Data").count(), 1, "{labels:?}");

    editor.type_text("\n");
    assert_eq!(editor.text(), "package a;\n\nimport lombok.Data;\n\n@Data\nclass Foo {}\n");
}

#[test]
fn an_idle_popup_asks_nothing_more() {
    // An incomplete reply is asked again as the word grows, and only then.
    let data = json!([{"label": "Data - lombok", "detail": "lombok.Data"}]);
    let mut editor = Editor::open(IMPORT, list(true, data));
    editor.server.initialized();
    editor.type_text("lombok.D");
    editor.settle();
    assert_eq!(editor.labels(), ["Data"]);
    let asked = editor.server.asked();

    editor.frames(vec![vec![]; 50]);
    editor.settle();
    assert_eq!(editor.server.asked(), asked);
    assert_eq!(asked.last().map(String::as_str), Some("2:15"), "the reply shown is for the whole word");
}

#[test]
fn a_popup_waiting_for_the_server_closes_when_its_word_ends() {
    for typed in ["Arra ", "Arra;", "Arra\n"] {
        let mut editor = Editor::open(IN_A_CLASS, array_list());
        editor.type_text("Arra");
        assert!(editor.completion.is_some(), "it waits for the server");
        editor.type_text(&typed["Arra".len()..]);
        assert!(editor.completion.is_none(), "{typed:?}");
        editor.server.initialized();
        editor.settle();
        assert!(editor.server.asked().is_empty(), "{typed:?}");
    }
}

#[test]
fn nothing_waits_where_no_server_is_to_come() {
    let (_, completion) = type_in_foo_java(IN_A_CLASS, "Arra", &[], None);
    assert!(completion.is_none());
}

/// Nothing is painted, so the arrows belong to the caret.
#[test]
fn a_popup_waiting_for_the_server_takes_no_keys() {
    let mut editor = Editor::open(IN_A_CLASS, array_list());
    let mut frames = typed_frames("Arra");
    frames.push(vec![key_event(egui::Key::ArrowUp)]);
    frames.extend(typed_frames("x"));
    editor.frames(frames);
    assert_eq!(editor.text(), "package a;\n\nclass Foxo {\n    Arra\n}\n");

    let mut editor = Editor::open(IN_A_CLASS, array_list());
    editor.type_text("Arra");
    editor.frames(vec![vec![key_event(egui::Key::Escape)]]);
    assert!(editor.completion.is_none());
}

fn json_keys() -> Value {
    let key = |name: &str, end: u32| {
        json!({
            "label": name,
            "kind": 10,
            "insertTextFormat": 2,
            "filterText": format!("\"{name}\""),
            "textEdit": {
                "range": {"start": {"line": 0, "character": 2}, "end": {"line": 0, "character": end}},
                "newText": format!("\"{name}\": {{$1}}"),
            },
        })
    };
    list(false, json!([key("scripts", 5), key("exports", 5)]))
}

/// The server names a key without its quotes and writes it with them.
#[test]
fn a_json_key_is_listed_from_its_first_letter_and_takes_the_quotes_along() {
    let mut editor = Editor::open_file("package.json", Language::new("json"), "{ \"|\" }", json_keys());
    editor.server.initialized();
    editor.type_text("s");
    editor.settle();
    assert_eq!(editor.labels(), ["scripts"]);
    editor.frames(vec![vec![key_event(egui::Key::Enter)]]);
    assert_eq!(editor.text(), "{ \"scripts\": {} }");
}

/// A `.` in a string asks for no members: what comes after it is still the
/// string's.
#[test]
fn a_dot_in_a_json_string_lists_nothing_of_its_own() {
    let mut editor = Editor::open_file("package.json", Language::new("json"), "{ \"1|\" }", json_keys());
    editor.type_text(".");
    editor.server.initialized();
    editor.settle();
    assert!(editor.labels().is_empty(), "{:?}", editor.labels());
}
