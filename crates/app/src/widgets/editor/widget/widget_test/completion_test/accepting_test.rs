//! What an accepted item, or an annotation typed to its end, writes.

use fg_core::Language;
use syntax::IncrementalParser;

use super::type_in_foo_java;
use crate::widgets::editor::code_action::CodeActionGutter;
use crate::widgets::editor::completion::CompletionState;
use crate::widgets::editor::references::FindReferencesState;
use crate::widgets::editor::rename::RenameBox;
use crate::widgets::editor::widget::widget_test::common_test::*;

#[test]
fn accepting_a_spring_annotation_inserts_it_and_adds_the_import_alphabetically() {
    let before = "package com.example;\n\nimport java.util.List;\n\nclass Foo {\n    ";
    let after = "\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let initial_caret = before.len();
    let mut frames: Vec<Vec<egui::Event>> = "@Compo"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();
    frames.push(vec![key_event(egui::Key::Enter)]);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    assert!(completion.is_none(), "accepting the completion should close the popup");
    let text = doc.buffer.to_string();
    assert_eq!(
        text,
        "package com.example;\n\nimport java.util.List;\nimport org.springframework.stereotype.Component;\n\nclass Foo {\n    @Component\n}\n"
    );
}

#[test]
fn accepting_a_spring_annotation_already_imported_does_not_duplicate_the_import() {
    let before =
        "package com.example;\n\nimport org.springframework.stereotype.Component;\n\n@Component\nclass Foo {\n    ";
    let after = "\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut completion = None;
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let initial_caret = before.len();
    let mut frames: Vec<Vec<egui::Event>> = "@Compo"
        .chars()
        .map(|c| vec![egui::Event::Text(c.to_string())])
        .collect();
    frames.push(vec![key_event(egui::Key::Enter)]);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        initial_caret,
        frames,
    );

    let text = doc.buffer.to_string();
    assert_eq!(
        text.matches("import org.springframework.stereotype.Component;").count(),
        1
    );
}

#[test]
fn accepting_a_server_type_completion_also_inserts_its_import() {
    let before = "package com.example;\n\nclass Foo {\n    void run() {\n        Arr";
    let after = "\n    }\n}\n";
    let source = format!("{before}{after}");
    let (_dir, mut doc) = open_fixture(&source, "Foo.java");
    let mut parser = parsed(Language::Java, &source);
    let mut config_properties = crate::panels::config_properties::ConfigPropertiesState::default();

    let anchor = before.len() - "Arr".len();
    let mut state = CompletionState::open(anchor, Vec::new());
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, before.len());
    tx.send(Ok(serde_json::json!({
        "isIncomplete": false,
        "items": [{
            "label": "ArrayList - java.util",
            "kind": 7,
            "detail": "java.util.ArrayList",
            "additionalTextEdits": [{
                "range": { "start": { "line": 1, "character": 0 }, "end": { "line": 1, "character": 0 } },
                "newText": "\nimport java.util.ArrayList;\n"
            }]
        }]
    })))
    .unwrap();
    state.poll_lsp();
    let mut completion = Some(state);

    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut completion,
        &mut config_properties,
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        before.len(),
        vec![vec![key_event(egui::Key::Enter)]],
    );

    assert!(completion.is_none(), "accepting closes the popup");
    assert_eq!(
        doc.buffer.to_string(),
        "package com.example;\n\nimport java.util.ArrayList;\n\nclass Foo {\n    void run() {\n        ArrayList\n    }\n}\n"
    );
}

/// The item as jdt.ls 1.60 sends it for a method of one of its favorite
/// static classes: the import replaces the blank lines after `package`.
#[test]
fn accepting_a_static_method_inserts_its_call_and_its_static_import() {
    let before = "package com.example;\n\nclass HomeTest {\n    void home() {\n        mvc.perform(ge";
    let source = format!("{before});\n    }}\n}}\n");
    let (_dir, mut doc) = open_fixture(&source, "HomeTest.java");
    let mut parser = parsed(Language::Java, &source);

    let mut state = CompletionState::open(before.len() - "ge".len(), Vec::new());
    let (tx, rx) = std::sync::mpsc::channel();
    state.set_pending_lsp(rx, before.len());
    tx.send(Ok(serde_json::json!([{
        "label": "get(String uriTemplate, Object... uriVariables) : MockHttpServletRequestBuilder",
        "kind": 2,
        "detail": "org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get(String uriTemplate, Object... uriVariables) : MockHttpServletRequestBuilder",
        "insertText": "get",
        "textEdit": {
            "range": { "start": { "line": 4, "character": 20 }, "end": { "line": 4, "character": 22 } },
            "newText": "get"
        },
        "additionalTextEdits": [{
            "range": { "start": { "line": 0, "character": 20 }, "end": { "line": 2, "character": 0 } },
            "newText": "\n\nimport static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;\n\n"
        }]
    }])))
    .unwrap();
    state.poll_lsp();

    // The character typed next shows where the caret was left.
    typing_session(
        &mut doc,
        &mut parser,
        None,
        &mut Some(state),
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut crate::lsp_state::LspState::default(),
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        before.len(),
        vec![vec![key_event(egui::Key::Enter)], vec![egui::Event::Text("1".to_string())]],
    );

    assert_eq!(
        doc.buffer.to_string(),
        "package com.example;\n\nimport static org.springframework.test.web.servlet.request.MockMvcRequestBuilders.get;\n\nclass HomeTest {\n    void home() {\n        mvc.perform(get(1));\n    }\n}\n"
    );
}

/// The reply lands while the user is still typing: the import goes in above
/// and the next character lands after the last one, not where it used to be.
#[test]
fn an_import_resolved_after_accepting_goes_in_without_moving_the_caret_off_its_text() {
    let before = "const a = 1;\n\n";
    let source = format!("{before}getTasks(1);\n");
    let (_dir, mut doc) = open_fixture(&source, "main.ts");
    let mut parser: Option<IncrementalParser> = None;
    let (tx, rx) = std::sync::mpsc::channel();
    let mut lsp = crate::lsp_state::LspState::default();
    lsp.push_pending_resolve(crate::completion_resolve::PendingResolve::new(&doc.path, before, rx));
    let start = serde_json::json!({ "line": 0, "character": 0 });
    let mut reply = Some(serde_json::json!({
        "label": "getTasks",
        "additionalTextEdits": [{ "range": { "start": start, "end": start }, "newText": "import { getTasks } from './api';\n" }]
    }));

    typing_session_with(
        &mut doc,
        &mut parser,
        None,
        &mut None,
        &mut crate::panels::config_properties::ConfigPropertiesState::default(),
        &mut lsp,
        &mut FindReferencesState::default(),
        &mut RenameBox::default(),
        &mut CodeActionGutter::default(),
        source.find("1)").unwrap() + 1,
        ["0", "2", "3"].map(|typed| vec![egui::Event::Text(typed.to_string())]).to_vec(),
        |frame| {
            if frame == 1 {
                tx.send(Ok(reply.take().unwrap())).unwrap();
            }
        },
    );

    assert_eq!(doc.buffer.to_string(), format!("import {{ getTasks }} from './api';\n{before}getTasks(1023);\n"));
}

const REQUEST_MAPPING: &str = "import org.springframework.web.bind.annotation.RequestMapping;";

/// Typing the whole name leaves the popup nothing to do, and `(` or a space
/// goes on without accepting it.
#[test]
fn an_annotation_typed_to_its_end_gets_its_import() {
    let source = "package a;\n\n|\nclass Foo {}\n";

    let (text, _) = type_in_foo_java(source, "@RequestMapping(1", &[], None);
    assert_eq!(text, format!("package a;\n\n{REQUEST_MAPPING}\n\n@RequestMapping(1)\nclass Foo {{}}\n"));

    let (text, _) = type_in_foo_java("package a;\n\nclass Foo {\n    void a(|) {}\n}\n", "@RequestBody B", &[], None);
    assert!(text.contains("import org.springframework.web.bind.annotation.RequestBody;"), "{text}");
    assert!(text.contains("void a(@RequestBody B)"), "the caret moves along with the text: {text}");
}

#[test]
fn an_annotation_typed_to_its_end_is_imported_only_when_it_is_the_one_meant() {
    let source = "package a;\n\n|\nclass Foo {}\n";
    let unchanged = |source: &str, typed: &str, beside: &[&str]| {
        let (text, _) = type_in_foo_java(source, typed, beside, None);
        assert!(!text.contains("import org.springframework.web.bind.annotation.RequestMapping;"), "{text}");
    };

    unchanged(source, "@RequestMappin(", &[]);
    unchanged(source, "RequestMapping(", &[]);
    unchanged(source, "// @RequestMapping (", &[]);
    unchanged(source, "@RequestMapping(", &["RequestMapping.java"]);
    unchanged("import org.springframework.web.bind.annotation.*;\n\n|\nclass Foo {}\n", "@RequestMapping(", &[]);
    unchanged("import b.RequestMapping;\n\n|\nclass Foo {}\n", "@RequestMapping(", &[]);
}
